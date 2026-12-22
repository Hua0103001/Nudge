#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
NRP v3（轻唤 Nudge Remote Protocol）参考实现 / 测试向量生成器

v2 相对 v1：头部新增 12 字节路由信息——"这条指令从哪来、发给谁"。
v3 相对 v2：报文结构不变，只加两个类型：
  * 0x04 DISCOVER / 0x88 DISCOVER_ACK —— 不鉴权，供手机在未知密钥时枚举电脑
  * 0x03 PAIR     / 0x87 PAIR_ACK     —— 手机以候选密钥签名，成功即绑定

报文结构：
    偏移  长度  内容
    0     4     "NUDG"
    4     1     版本 = 0x03
    5     1     类型
    6     2     seq (uint16 BE)
    8     4     ts  (unix 秒, uint32 BE)
    12    6     目标 MAC（全 00 表示"任意设备"，仅 QUERY / DISCOVER 使用）
    18    6     发送方 ID（6 字节随机标识，不得全 00）
    24    n     负载（UTF-8 JSON，可为空）
    24+n  16    HMAC-SHA256(PSK, bytes[0..24+n)) 取前 16 字节（DISCOVER_ACK 为全 0）

用途：
  1. 生成黄金测试向量，供 Rust 与 Kotlin 两端做字节级互测
  2. 校验任意报文的合法性
  3. 生成伪造包，用于验收项 A7（抗干扰测试）

本文件是协议的"单一事实来源"，Rust / Kotlin 出现分歧时以本文件输出为准。

用法：
  python ref_proto.py vectors                    打印并写出 tools/test_vectors.json
  python ref_proto.py verify <hex>               校验一段十六进制报文
  python ref_proto.py fuzz <ip> <count>          向目标发送随机 UDP 包（A7 测试用）
  python ref_proto.py discover <ip>              发 DISCOVER 并打印回执（不需要密钥）
  python ref_proto.py probe <ip> [--to MAC]      发 QUERY 并打印回执
  python ref_proto.py pair <ip> --to MAC [--key K]  用密钥配对，成功后电脑会绑定本脚本 ID
  python ref_proto.py shutdown <ip> --yes [--to MAC]
  python ref_proto.py cancel <ip> [--to MAC]
"""

import hashlib
import hmac
import json
import os
import random
import socket
import struct
import sys
from datetime import datetime, timezone

# ---------------------------------------------------------------- 常量

MAGIC = b"NUDG"
VERSION = 3
PORT = 39741
HEADER_LEN = 24
TAG_LEN = 16
TIME_WINDOW = 300  # 秒
ANY_MAC = b"\x00" * 6

T_QUERY = 0x01
T_INFO = 0x02
T_PAIR = 0x03        # 配对：手机用候选密钥签名
T_DISCOVER = 0x04    # 发现：不鉴权
T_SHUTDOWN = 0x81
T_ACK = 0x82
T_CANCEL = 0x83
T_CANCEL_ACK = 0x84
T_REBOOT = 0x85      # 预留
T_SLEEP = 0x86       # 预留
T_PAIR_ACK = 0x87
T_DISCOVER_ACK = 0x88
T_REJECT = 0x8E      # 明确拒绝（目标不是本机 / 发送方不在名单内 / 配对密钥不对）
T_UNSUPPORTED = 0x8F

TYPE_NAMES = {
    T_QUERY: "QUERY", T_INFO: "INFO", T_PAIR: "PAIR", T_DISCOVER: "DISCOVER",
    T_SHUTDOWN: "SHUTDOWN", T_ACK: "ACK", T_CANCEL: "CANCEL",
    T_CANCEL_ACK: "CANCEL_ACK", T_REBOOT: "REBOOT", T_SLEEP: "SLEEP",
    T_PAIR_ACK: "PAIR_ACK", T_DISCOVER_ACK: "DISCOVER_ACK",
    T_REJECT: "REJECT", T_UNSUPPORTED: "UNSUPPORTED",
}

# 测试用固定密钥（生产环境随机生成，不得沿用此值）
TEST_PSK = "0123456789abcdef0123456789abcdef"
# 测试向量中固定的设备身份与发送方身份
PC_MAC = bytes.fromhex("a85e45112233")
PHONE_ID = bytes.fromhex("d1d2d3d4d5d6")


# ---------------------------------------------------------------- 编码

def build(typ, seq, ts, payload=b"", psk=TEST_PSK, dst=ANY_MAC, src=PHONE_ID):
    """构造一个合法报文。dst 全 00 = 任意设备；src 不得全 00。"""
    if isinstance(payload, str):
        payload = payload.encode("utf-8")
    if isinstance(psk, str):
        psk = psk.encode("utf-8")
    assert len(dst) == 6 and len(src) == 6, "MAC / 设备 ID 必须是 6 字节"
    head = (MAGIC + bytes([VERSION, typ]) + struct.pack(">H", seq)
            + struct.pack(">I", ts) + dst + src + payload)
    tag = hmac.new(psk, head, hashlib.sha256).digest()[:TAG_LEN]
    return head + tag


def build_public(typ, seq, ts, payload=b"", dst=ANY_MAC, src=PHONE_ID):
    """构造**不签名**的报文（标签 16 字节全 0）。只允许 DISCOVER_ACK 使用。"""
    if isinstance(payload, str):
        payload = payload.encode("utf-8")
    head = (MAGIC + bytes([VERSION, typ]) + struct.pack(">H", seq)
            + struct.pack(">I", ts) + dst + src + payload)
    return head + b"\x00" * TAG_LEN


class Parsed(object):
    __slots__ = ("version", "typ", "seq", "ts", "dst", "src", "payload", "tag")

    def __repr__(self):
        return "<NRP %s v%d seq=%d ts=%d dst=%s src=%s payload=%r>" % (
            TYPE_NAMES.get(self.typ, hex(self.typ)), self.version,
            self.seq, self.ts, self.dst.hex(), self.src.hex(), self.payload)


def parse(data):
    """仅做结构解析，不做鉴权。结构非法返回 None。"""
    if len(data) < HEADER_LEN + TAG_LEN:
        return None
    if data[0:4] != MAGIC:
        return None
    p = Parsed()
    p.version = data[4]
    p.typ = data[5]
    p.seq = struct.unpack(">H", data[6:8])[0]
    p.ts = struct.unpack(">I", data[8:12])[0]
    p.dst = data[12:18]
    p.src = data[18:24]
    p.payload = data[HEADER_LEN:len(data) - TAG_LEN]
    p.tag = data[len(data) - TAG_LEN:]
    return p


def verify(data, psk=TEST_PSK, now=None):
    """完整校验：结构 + HMAC + 时间窗 + 发送方非零。返回 (ok, reason, parsed)"""
    if isinstance(psk, str):
        psk = psk.encode("utf-8")
    p = parse(data)
    if p is None:
        return False, "bad-structure", None
    if p.version != VERSION:
        return False, "bad-version", p
    if p.src == ANY_MAC:
        return False, "bad-sender", p
    head = data[:len(data) - TAG_LEN]
    expect = hmac.new(psk, head, hashlib.sha256).digest()[:TAG_LEN]
    if not hmac.compare_digest(expect, p.tag):
        return False, "bad-hmac", p
    if now is None:
        now = int(datetime.now(timezone.utc).timestamp())
    if abs(now - p.ts) > TIME_WINDOW:
        return False, "stale-timestamp", p
    return True, "ok", p


def json_payload(obj):
    """紧凑 JSON，键序保持传入顺序，与 Kotlin 端手工拼接结果一致。"""
    return json.dumps(obj, separators=(",", ":"), ensure_ascii=False)


# ---------------------------------------------------------------- 测试向量

def make_vectors():
    ip_info = {
        "name": "DESKTOP-8K2L",
        "mac": "A8:5E:45:11:22:33",
        "ip": "192.168.1.20",
        "iface": "eth0",
        "wol": True,
        "ver": "1.0.0",
        "os": "Windows 11 23H2",
        "state": "idle",
        "remain": 0,
        "paired": False,
        "ts": 1766043603,
    }
    info_payload = json_payload(ip_info)
    public_info = {
        "name": "DESKTOP-8K2L",
        "mac": "A8:5E:45:11:22:33",
        "ip": "192.168.1.20",
        "iface": "eth0",
        "wol": True,
        "ver": "1.0.0",
        "os": "Windows 11 23H2",
        "paired": False,
    }
    public_payload = json_payload(public_info)

    # (case, label, typ, seq, ts, payload, dst, src)
    cases = [
        ("query",    "查询包（目标任意）", T_QUERY,    0x1234, 1766043600, "", ANY_MAC, PHONE_ID),
        ("pair",     "配对包（候选密钥签名）", T_PAIR, 0x0301, 1766043610,
         json_payload({"model": "Pixel-7"}), PC_MAC, PHONE_ID),
        ("shutdown", "关机包（指定目标）", T_SHUTDOWN, 0x0000, 1766043601, "", PC_MAC, PHONE_ID),
        ("cancel",   "取消包（指定目标）", T_CANCEL,   0xFFFF, 1766043602, "", PC_MAC, PHONE_ID),
        ("info",     "信息回复",          T_INFO,     0xABCD, 1766043603, info_payload, PHONE_ID, PC_MAC),
        ("ack",      "关机回执",          T_ACK,      0x0102, 1766043604,
         json_payload({"ok": True, "delay": 10}), PHONE_ID, PC_MAC),
        ("pair_ack", "配对成功回执",      T_PAIR_ACK, 0x0302, 1766043611,
         json_payload({"ok": True, "already": False, "name": "DESKTOP-8K2L",
                       "mac": "A8:5E:45:11:22:33", "ver": "1.0.0"}), PHONE_ID, PC_MAC),
        ("reject",   "目标不符的拒绝",     T_REJECT,   0x0103, 1766043605,
         json_payload({"ok": False, "err": "not-me"}), PHONE_ID, PC_MAC),
    ]

    vectors = []
    for key, label, typ, seq, ts, payload, dst, src in cases:
        raw = build(typ, seq, ts, payload, dst=dst, src=src)
        vectors.append({
            "case": key,
            "label": label,
            "type": typ,
            "seq": seq,
            "ts": ts,
            "dst": dst.hex(),
            "src": src.hex(),
            "payload": payload,
            "len": len(raw),
            "hex": raw.hex(),
        })

    # 不鉴权的两条报文（标签全 0）
    for key, label, typ, seq, ts, payload, dst, src in [
        ("discover", "发现请求（不鉴权）", T_DISCOVER, 0x0401, 1766043612, "", ANY_MAC, PHONE_ID),
        ("discover_ack", "发现回执（不鉴权）", T_DISCOVER_ACK, 0x0402, 1766043613,
         public_payload, PHONE_ID, PC_MAC),
    ]:
        raw = build_public(typ, seq, ts, payload, dst=dst, src=src)
        vectors.append({
            "case": key,
            "label": label,
            "type": typ,
            "seq": seq,
            "ts": ts,
            "dst": dst.hex(),
            "src": src.hex(),
            "payload": payload,
            "len": len(raw),
            "hex": raw.hex(),
            "public": True,
        })

    # 反例 1：篡改类型字节
    raw = bytearray(build(T_SHUTDOWN, 0x0000, 1766043601, "", dst=PC_MAC))
    raw[5] = T_QUERY
    vectors.append({
        "case": "tampered", "label": "篡改类型（应拒绝）", "type": "n/a",
        "seq": 0, "ts": 1766043601, "dst": PC_MAC.hex(), "src": PHONE_ID.hex(),
        "payload": "", "len": len(raw), "hex": bytes(raw).hex(),
        "expect": "reject:bad-hmac",
    })

    # 反例 2：错误密钥
    raw = build(T_SHUTDOWN, 0x5555, 1766043605, "", psk="0000wrongkey0000", dst=PC_MAC)
    vectors.append({
        "case": "wrongkey", "label": "错误密钥（应拒绝）", "type": T_SHUTDOWN,
        "seq": 0x5555, "ts": 1766043605, "dst": PC_MAC.hex(), "src": PHONE_ID.hex(),
        "payload": "", "len": len(raw), "hex": raw.hex(),
        "expect": "reject:bad-hmac",
    })

    # 反例 2b：配对密钥错误 —— 电脑端应明确返回 bad-key，而非静默
    raw = build(T_PAIR, 0x0303, 1766043614, "", psk="99999999", dst=PC_MAC)
    vectors.append({
        "case": "badkey", "label": "配对密钥不对（应回 REJECT bad-key）", "type": T_PAIR,
        "seq": 0x0303, "ts": 1766043614, "dst": PC_MAC.hex(), "src": PHONE_ID.hex(),
        "payload": "", "len": len(raw), "hex": raw.hex(),
        "expect": "engine:bad-key",
    })

    # 反例 3：发送方 ID 全零
    raw = build(T_SHUTDOWN, 0x6666, 1766043606, "", dst=PC_MAC, src=ANY_MAC)
    vectors.append({
        "case": "nosender", "label": "发送方 ID 全零（应拒绝）", "type": T_SHUTDOWN,
        "seq": 0x6666, "ts": 1766043606, "dst": PC_MAC.hex(), "src": ANY_MAC.hex(),
        "payload": "", "len": len(raw), "hex": raw.hex(),
        "expect": "reject:bad-sender",
    })

    # 反例 4：目标 MAC 非本机（结构合法，引擎层应返回 not-me，不执行）
    raw = build(T_SHUTDOWN, 0x7777, 1766043607, "", dst=bytes.fromhex("001122334455"))
    vectors.append({
        "case": "notme", "label": "目标非本机（应回 REJECT，不执行）", "type": T_SHUTDOWN,
        "seq": 0x7777, "ts": 1766043607, "dst": "001122334455", "src": PHONE_ID.hex(),
        "payload": "", "len": len(raw), "hex": raw.hex(),
        "expect": "engine:not-me",
    })

    return {"version": VERSION, "psk": TEST_PSK,
            "pc_mac": PC_MAC.hex(), "phone_id": PHONE_ID.hex(),
            "vectors": vectors}


def cmd_vectors():
    data = make_vectors()
    out_path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "test_vectors.json")
    with open(out_path, "w", encoding="utf-8") as f:
        json.dump(data, f, ensure_ascii=False, indent=2)
    print("NRP v%d  PSK = %s" % (data["version"], data["psk"]))
    print("%-10s %-4s %-6s %-12s %-14s %s" % ("case", "len", "seq", "dst", "src", "hex"))
    for v in data["vectors"]:
        print("%-10s %-4d %-6s %-12s %-14s %s" % (
            v["case"], v["len"], v.get("seq"), v.get("dst"), v.get("src"),
            v["hex"][:48] + (".." if len(v["hex"]) > 48 else "")))
    print("\nfull hex:")
    for v in data["vectors"]:
        print("  %-10s %s" % (v["case"], v["hex"]))
    print("\nwritten: %s" % out_path)


def cmd_verify(hexstr):
    raw = bytes.fromhex(hexstr.strip())
    ok, reason, p = verify(raw)
    print("len     = %d" % len(raw))
    print("result  = %s (%s)" % ("OK" if ok else "REJECT", reason))
    print("parsed  = %r" % (p,))
    if ok and p.payload:
        print("json    = %s" % p.payload.decode("utf-8"))


def cmd_fuzz(host, count):
    count = int(count)
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sent = 0
    for _ in range(count):
        n = random.choice([0, 1, 12, 24, 40, 40, 64, 200])
        blob = bytearray(os.urandom(n))
        if n >= 40 and random.random() < 0.6:
            blob[0:4] = MAGIC          # 头部正确、HMAC 错误：最有害的一类伪造包
            blob[4] = VERSION
            blob[5] = random.choice([T_SHUTDOWN, T_CANCEL, T_QUERY])
        sock.sendto(bytes(blob), (host, PORT))
        sent += 1
    print("sent %d packets to %s:%d" % (sent, host, PORT))


def load_psk():
    """
    取 PSK：优先环境变量 NUDGE_PSK，其次安装目录里的 config.toml
    （`C:\\Program Files\\Nudge\\config.toml`；老版本在 %ProgramData%\\Nudge 也认）。
    读不到就用测试密钥（并提示）。
    """
    env = os.environ.get("NUDGE_PSK")
    if env:
        return env.strip(), "环境变量 NUDGE_PSK"
    cands = []
    env_dir = os.environ.get("NUDGE_DATA_DIR")
    if env_dir:
        cands.append(os.path.join(env_dir, "config.toml"))
    cands.append(os.path.join(os.environ.get("ProgramFiles", r"C:\Program Files"), "Nudge", "config.toml"))
    cands.append(os.path.join(os.environ.get("ProgramData", r"C:\ProgramData"), "Nudge", "config.toml"))
    for cand in cands:
        if not os.path.isfile(cand):
            continue
        with open(cand, "r", encoding="utf-8") as f:
            for line in f:
                line = line.strip()
                if line.startswith("psk") and "=" in line:
                    val = line.split("=", 1)[1].split("#")[0].strip().strip('"').strip("'")
                    if val:
                        return val, cand
    return TEST_PSK, "内置测试密钥（未找到配置文件）"


def load_sender_id():
    """本机脚本自己的发送方 ID：可用 NUDGE_SENDER_ID 覆盖，默认固定测试值。"""
    env = os.environ.get("NUDGE_SENDER_ID", "").strip().replace(":", "")
    if len(env) == 12:
        return bytes.fromhex(env)
    return PHONE_ID


def _parse_mac(text):
    if not text:
        return ANY_MAC
    h = text.replace(":", "").replace("-", "")
    if len(h) != 12:
        raise ValueError("MAC 需要 12 位十六进制：%s" % text)
    return bytes.fromhex(h)


def _roundtrip(host, port, typ, psk, payload="", expect=None, timeout=3.0, dst=ANY_MAC,
               src=None):
    """发一包、等一包。返回 (ok, 说明, 解析结果)"""
    if src is None:
        src = load_sender_id()
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.settimeout(timeout)
    seq = random.randint(1, 0xFFFF)
    ts = int(datetime.now(timezone.utc).timestamp())
    raw = build(typ, seq, ts, payload, psk=psk, dst=dst, src=src)
    try:
        sock.sendto(raw, (host, port))
    except OSError as e:
        sock.close()
        return False, "发送失败：%s" % e, None
    try:
        data, _ = sock.recvfrom(4096)
    except socket.timeout:
        sock.close()
        return False, "超时（%0.1f 秒内没有收到回包）" % timeout, None
    except OSError as e:
        sock.close()
        return False, "接收失败：%s" % e, None
    sock.close()

    ok, reason, p = verify(data, psk=psk)
    if not ok:
        return False, "回包校验失败：%s" % reason, p
    if expect is not None and p.typ != expect:
        detail = ""
        if p.typ == T_REJECT:
            detail = "（拒绝原因：%s）" % p.payload.decode("utf-8", "replace")
        return False, "回包类型不符：期望 0x%02X，实际 0x%02X%s" % (
            expect, p.typ, detail), p
    return True, "ok", p


def cmd_probe(host, port=None, to=None):
    psk, src = load_psk()
    port = int(port) if port else PORT
    dst = _parse_mac(to)
    print("PSK 来源：%s" % src)
    print("向 %s:%d 发 QUERY（目标 %s）..." % (host, port, "任意" if dst == ANY_MAC else dst.hex()))
    ok, msg, p = _roundtrip(host, port, T_QUERY, psk, expect=T_INFO, dst=dst)
    if not ok:
        print("失败：%s" % msg)
        print("排查：服务是否在跑、PSK 是否一致、防火墙是否放行 UDP %d" % port)
        return 1
    body = p.payload.decode("utf-8")
    print("成功：%s" % body)
    obj = json.loads(body)
    print("\n摘要：")
    print("  主机名   %s" % obj.get("name"))
    print("  MAC      %s（%s）" % (obj.get("mac"), "可唤醒" if obj.get("wol") else "不可唤醒"))
    print("  IP       %s / %s" % (obj.get("ip"), obj.get("iface")))
    print("  系统     %s" % obj.get("os"))
    print("  状态     %s，剩余 %s 秒" % (obj.get("state"), obj.get("remain")))
    skew = p.ts - int(datetime.now(timezone.utc).timestamp())
    print("  时钟差   %+d 秒（电脑 − 本机）" % skew)
    return 0


def cmd_discover(host, port=None, timeout=3.0):
    """不需要密钥：发 DISCOVER，打印对方的公开信息（名称 / MAC / 能否唤醒）"""
    port = int(port) if port else PORT
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.settimeout(timeout)
    raw = build_public(T_DISCOVER, random.randint(1, 0xFFFF),
                       int(datetime.now(timezone.utc).timestamp()),
                       "", dst=ANY_MAC, src=load_sender_id())
    try:
        sock.sendto(raw, (host, port))
        data, _ = sock.recvfrom(4096)
    except socket.timeout:
        sock.close()
        print("失败：%0.1f 秒内没有回包（服务没运行 / 被防火墙拦 / 不在同一网段）" % timeout)
        return 1
    finally:
        try:
            sock.close()
        except OSError:
            pass
    p = parse(data)
    if p is None:
        print("回包结构非法")
        return 1
    print("回包：%r" % (p,))
    if p.typ == T_DISCOVER_ACK and p.payload:
        print("公开信息：%s" % p.payload.decode("utf-8", "replace"))
        return 0
    print("回包类型不是 DISCOVER_ACK")
    return 1


def cmd_pair(host, port=None, to=None, key=None):
    psk = key if key else load_psk()[0]
    if not to:
        print("配对必须点名目标：加 --to <MAC>，否则不知道要配哪台电脑")
        return 2
    port = int(port) if port else PORT
    dst = _parse_mac(to)
    print("用密钥 %s 向 %s:%d 配对（目标 MAC %s）..." % (psk, host, port, dst.hex()))
    ok, msg, p = _roundtrip(host, port, T_PAIR, psk, expect=T_PAIR_ACK, dst=dst)
    if not ok:
        print("失败：%s" % msg)
        return 1
    print("配对成功：%s" % p.payload.decode("utf-8"))
    return 0


def cmd_shutdown(host, port=None, confirm=False, to=None):
    if not confirm:
        print("拒绝执行：关机指令会真的关掉目标电脑。")
        print("确认要测试时加 --yes：python tools\\ref_proto.py shutdown %s --yes" % host)
        return 2
    psk, src = load_psk()
    port = int(port) if port else PORT
    dst = _parse_mac(to)
    print("PSK 来源：%s" % src)
    print("向 %s:%d 发 SHUTDOWN（目标 %s）..." % (host, port, "任意" if dst == ANY_MAC else dst.hex()))
    ok, msg, p = _roundtrip(host, port, T_SHUTDOWN, psk, expect=T_ACK, dst=dst)
    if not ok:
        print("失败：%s" % msg)
        return 1
    print("回执：%s" % p.payload.decode("utf-8"))
    return 0


def cmd_cancel(host, port=None, to=None):
    psk, src = load_psk()
    port = int(port) if port else PORT
    dst = _parse_mac(to)
    print("PSK 来源：%s" % src)
    print("向 %s:%d 发 CANCEL（目标 %s）..." % (host, port, "任意" if dst == ANY_MAC else dst.hex()))
    ok, msg, p = _roundtrip(host, port, T_CANCEL, psk, expect=T_CANCEL_ACK, dst=dst)
    if not ok:
        print("失败：%s" % msg)
        return 1
    print("回执：%s" % p.payload.decode("utf-8"))
    return 0


def _flag_value(flags, name):
    for f in flags:
        if f.startswith(name + "="):
            return f.split("=", 1)[1]
    return None


if __name__ == "__main__":
    if len(sys.argv) < 2:
        print(__doc__)
        sys.exit(1)
    cmd = sys.argv[1]
    rest = [a for a in sys.argv[2:] if not a.startswith("-")]
    flags = [a for a in sys.argv[2:] if a.startswith("-")]
    to = _flag_value(flags, "--to")
    key = _flag_value(flags, "--key")
    if cmd == "vectors":
        cmd_vectors()
    elif cmd == "verify":
        cmd_verify(sys.argv[2])
    elif cmd == "fuzz":
        cmd_fuzz(sys.argv[2], sys.argv[3])
    elif cmd == "discover":
        sys.exit(cmd_discover(rest[0], rest[1] if len(rest) > 1 else None))
    elif cmd == "probe":
        sys.exit(cmd_probe(rest[0], rest[1] if len(rest) > 1 else None, to))
    elif cmd == "pair":
        sys.exit(cmd_pair(rest[0], rest[1] if len(rest) > 1 else None, to, key))
    elif cmd == "shutdown":
        sys.exit(cmd_shutdown(rest[0], rest[1] if len(rest) > 1 else None, "--yes" in flags, to))
    elif cmd == "cancel":
        sys.exit(cmd_cancel(rest[0], rest[1] if len(rest) > 1 else None, to))
    else:
        print(__doc__)
