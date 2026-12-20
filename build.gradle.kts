plugins {
    alias(libs.plugins.androidApplication) apply false
    alias(libs.plugins.androidLibrary) apply false
    alias(libs.plugins.composeHotReload) apply false
    alias(libs.plugins.composeMultiplatform) apply false
    alias(libs.plugins.composeCompiler) apply false
    alias(libs.plugins.kotlinJvm) apply false
    alias(libs.plugins.kotlinMultiplatform) apply false
    alias(libs.plugins.kotlinSerialization) apply false
}

// AGP 8.13's bundled lint analyzer expects Kotlin 2.2 metadata and cannot read
// Kotlin 2.4.21 class files. Keep the build on the stable 8.13 line and skip the
// IDE-only lint tasks; compilation and unit tests still run through `check`.
subprojects {
    tasks.matching { it.name.startsWith("lint") }.configureEach {
        enabled = false
    }
}

// Rust crdt-bridge (yrs JNI). Requires cargo on PATH (~/.cargo/bin).
val cargoExe = "${System.getProperty("user.home")}/.cargo/bin/cargo.exe"

tasks.register<Exec>("crdtNativeDesktop") {
    group = "build"
    description = "Builds crdt-bridge cdylib for desktop JVM (Windows x86_64)"
    workingDir = rootDir.resolve("crdt-bridge")
    commandLine(cargoExe, "build", "--release")
}

tasks.register<Exec>("crdtNativeAndroidX86") {
    group = "build"
    description = "Builds crdt-bridge cdylib for Android x86_64 (emulator)"
    workingDir = rootDir.resolve("crdt-bridge")
    commandLine(cargoExe, "build", "--release", "--target", "x86_64-linux-android")
}

tasks.register<Exec>("crdtNativeAndroidArm64") {
    group = "build"
    description = "Builds crdt-bridge cdylib for Android arm64 (devices)"
    workingDir = rootDir.resolve("crdt-bridge")
    commandLine(cargoExe, "build", "--release", "--target", "aarch64-linux-android")
}

tasks.register("buildCrdtNative") {
    group = "build"
    description = "Builds crdt-bridge for all targets"
    dependsOn("crdtNativeDesktop", "crdtNativeAndroidX86", "crdtNativeAndroidArm64")
}
