import org.jetbrains.compose.desktop.application.dsl.TargetFormat
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.kotlinMultiplatform)
    alias(libs.plugins.androidApplication)
    alias(libs.plugins.composeMultiplatform)
    alias(libs.plugins.composeCompiler)
    alias(libs.plugins.composeHotReload)
    alias(libs.plugins.kotlinSerialization)
}

kotlin {
    androidTarget {
        compilerOptions {
            jvmTarget.set(JvmTarget.JVM_17)
        }
    }

    jvm("desktop") {
        compilerOptions {
            jvmTarget.set(JvmTarget.JVM_17)
        }
    }

    sourceSets {
        commonMain.dependencies {
            implementation(project(":shared"))
            implementation(libs.compose.runtime)
            implementation(libs.compose.foundation)
            implementation(libs.compose.material3)
            implementation(libs.compose.ui)
            implementation(libs.kotlinx.coroutines.core)
            implementation(libs.kotlinx.serialization.json)
        }
        androidMain.dependencies {
            implementation(libs.androidx.activity.compose)
            implementation(libs.compose.uiToolingPreview)
        }
        named("desktopMain").dependencies {
            implementation(compose.desktop.currentOs)
            implementation(libs.kotlinx.coroutines.swing)
        }
        named("desktopTest").dependencies {
            implementation(libs.kotlin.test)
            implementation(libs.kotlin.test.junit)
            implementation(libs.junit)
            implementation(libs.compose.uiTestJunit4)
            implementation(libs.kotlinx.coroutines.test)
        }
    }
}

android {
    namespace = "net.yukinet.lapis"
    compileSdk = libs.versions.android.compileSdk.get().toInt()

    defaultConfig {
        applicationId = "net.yukinet.lapis"
        minSdk = libs.versions.android.minSdk.get().toInt()
        targetSdk = libs.versions.android.targetSdk.get().toInt()
        versionCode = 1
        versionName = "0.1.0"
    }

    buildTypes {
        getByName("release") {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        resources {
            excludes += "/META-INF/{AL2.0,LGPL2.1}"
        }
    }
}

compose.desktop {
    application {
        mainClass = "net.yukinet.lapis.MainKt"

        nativeDistributions {
            targetFormats(TargetFormat.Msi, TargetFormat.Dmg, TargetFormat.Deb)
            packageName = "Lapis"
            packageVersion = "0.1.0"
        }
    }
}

// Native crdt-bridge (yrs JNI): package Android .so files and set the load
// path for desktop runs/tests.
val crdtDll = rootDir.resolve("crdt-bridge/target/release/lapis_crdt.dll").absolutePath

tasks.register<Copy>("copyCrdtNativeAndroid") {
    dependsOn(rootProject.tasks.named("buildCrdtNative"))
    from(rootDir.resolve("crdt-bridge/target/x86_64-linux-android/release")) {
        include("*.so")
        into("x86_64")
    }
    from(rootDir.resolve("crdt-bridge/target/aarch64-linux-android/release")) {
        include("*.so")
        into("arm64-v8a")
    }
    into(file("src/androidMain/jniLibs"))
}

tasks.named("preBuild") {
    dependsOn("copyCrdtNativeAndroid")
}

tasks.named<Test>("desktopTest") {
    dependsOn(rootProject.tasks.named("crdtNativeDesktop"))
    systemProperty("lapis.crdt.path", crdtDll)
}

tasks.matching { it.name == "run" || it.name == "hotRunDesktop" }.configureEach {
    dependsOn(rootProject.tasks.named("crdtNativeDesktop"))
    if (this is JavaExec) {
        systemProperty("lapis.crdt.path", crdtDll)
    }
}
