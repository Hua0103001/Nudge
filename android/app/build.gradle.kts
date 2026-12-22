// 轻唤 Nudge 安卓端 Gradle 构建脚本
// 不引入 AndroidX / Material / coroutines，以将 APK 体积控制在 3 MB 以内。
// 依赖 Android Gradle Plugin 8.x 与 Kotlin 2.0.x。

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.nudge.remote"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.nudge.remote"
        minSdk = 24
        targetSdk = 35
        versionCode = 1
        versionName = "1.0.0"
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
        debug {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }
    kotlinOptions {
        jvmTarget = "11"
    }

    // 仅保留所需 ABI 与资源维度，避免体积膨胀
    packaging {
        resources.excludes += setOf("META-INF/*.version", "META-INF/*.kotlin_module")
    }
}

dependencies {
    // 仅依赖 Kotlin 标准库，由 R8 裁剪至实际引用范围
    implementation(kotlin("stdlib"))
}
