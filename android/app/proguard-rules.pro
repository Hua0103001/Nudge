# 轻唤 Nudge · R8 规则
# 应用没有反射、没有序列化框架，保留默认规则即可；这里只留说明与两个安全项。

# 协议类方法不能被裁掉（自测入口与调试打印会用到）
-keep class com.nudge.remote.DbProto { *; }
-keep class com.nudge.remote.DbProto$* { *; }

# 保留行号，便于看崩溃堆栈
-keepattributes SourceFile,LineNumberTable
-renamesourcefileattribute SourceFile
