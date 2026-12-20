import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.kotlinJvm)
    alias(libs.plugins.kotlinSerialization)
    application
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

java {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
}

dependencies {
    implementation(project(":shared"))
    implementation(libs.ktor.server.core)
    implementation(libs.ktor.server.cio)
    implementation(libs.ktor.server.contentNegotiation)
    implementation(libs.ktor.server.statusPages)
    implementation(libs.ktor.server.websockets)
    implementation(libs.ktor.serialization.kotlinxJson)
    implementation(libs.exposed.core)
    implementation(libs.exposed.dao)
    implementation(libs.exposed.jdbc)
    implementation(libs.flyway.core)
    implementation(libs.sqlite.jdbc)
    implementation(libs.logback.classic)

    testImplementation(libs.ktor.server.testHost)
    testImplementation(libs.ktor.client.contentNegotiation)
    testImplementation(libs.kotlinx.coroutines.core)
    testImplementation(libs.kotlin.test.junit)
    testImplementation(libs.junit)
}

application {
    mainClass = "net.yukinet.lapis.server.MainKt"
}

// Native crdt-bridge (yrs JNI) for realtime sync tests and runs.
val crdtDll = rootDir.resolve("crdt-bridge/target/release/lapis_crdt.dll").absolutePath

tasks.named<Test>("test") {
    dependsOn(rootProject.tasks.named("crdtNativeDesktop"))
    systemProperty("lapis.crdt.path", crdtDll)
}

tasks.named<JavaExec>("run") {
    dependsOn(rootProject.tasks.named("crdtNativeDesktop"))
    systemProperty("lapis.crdt.path", crdtDll)
}
