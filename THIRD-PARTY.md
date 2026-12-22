# 第三方组件与许可

本项目自身以 [MIT](LICENSE) 发布。构建产物中含下列第三方代码，按各自许可证要求在此声明。

## Windows 端（`Nudge.exe`）

无第三方运行时依赖。仅链接 Windows 系统库（`user32`、`gdi32`、`gdiplus`、`wtsapi32`、`advapi32`、`iphlpapi` 等），随操作系统提供，不随本项目分发。

## Android 端（`Nudge.apk`）

| 组件 | 版本 | 许可证 | 说明 |
| --- | --- | --- | --- |
| Kotlin 标准库（kotlin-stdlib） | 2.0.21 | Apache License 2.0 | 编译期由 `tools/build-apk.ps1` 的 `d8` 步骤打入 APK，是 APK 里唯一的第三方代码 |

Kotlin 标准库版权归 JetBrains s.r.o. 所有，许可证全文见
<https://github.com/JetBrains/kotlin/blob/master/license/LICENSE.txt>。

编译工具链（JDK、Kotlin 编译器、Android SDK Build-Tools、`trove4j`、`annotations`、
`kotlin-reflect`、`kotlinx-coroutines-core-jvm`）只在构建机器上运行，不进入 APK，也不在本仓库内分发。
