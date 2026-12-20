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
