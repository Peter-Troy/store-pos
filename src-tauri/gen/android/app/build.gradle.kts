import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

// Store POS, Step 7: STOREPOS_ANDROID_TEST=1 (npm run android:build:test) builds the
// separate "Store POS TEST" app. It has its own app id, so it installs beside the real
// app with its own data, and the engine opens the test shop (no cloud) when it sees this
// id (mode.rs, ANDROID_TEST_APP_ID). The Kotlin code keeps namespace com.storepos.app.
val storeposTestApp = providers.environmentVariable("STOREPOS_ANDROID_TEST").orNull == "1"
val storeposAppName = if (storeposTestApp) "Store POS TEST" else "Store POS"

// Store POS, Step 7 (T7-14, F7-29): the tablet's version is the PC's version, from
// src-tauri/Cargo.toml (the single source of truth). scripts/release-android.mjs passes
// the same number in STOREPOS_ANDROID_VERSION. Android refuses an update
// whose versionCode is not higher than the installed one, so the code counts up with the
// version: 0.8.2 -> 8002, 0.9.0 -> 9000, 1.2.3 -> 1002003 (minor and patch stay below 1000).
val storeposVersion: String = providers.environmentVariable("STOREPOS_ANDROID_VERSION").orNull
    ?: Regex("""(?m)^version\s*=\s*"([^"]+)"""")
        .find(file("../../../Cargo.toml").readText())?.groupValues?.get(1)
    ?: throw GradleException("Could not read the version from src-tauri/Cargo.toml.")
val storeposVersionCode: Int = run {
    val parts = storeposVersion.split("-", "+")[0].split(".").map { it.toIntOrNull() }
    if (parts.size != 3 || parts.any { it == null } || parts[1]!! >= 1000 || parts[2]!! >= 1000) {
        throw GradleException("Version \"$storeposVersion\" must look like 0.8.2 (minor and patch below 1000).")
    }
    parts[0]!! * 1_000_000 + parts[1]!! * 1_000 + parts[2]!!
}

// Store POS, Step 7 (T7-13): release builds are signed with the shop's own key, kept in
// %USERPROFILE%\StorePOS-keys and NEVER in this project. The
// tablet only accepts an update signed with the same key, so that folder is backed up to
// a USB drive (docs/release-checklist.md). Debug builds (the emulator) keep Android's
// debug key and need none of this.
val storeposKeyDir = File(System.getProperty("user.home"), "StorePOS-keys")
val storeposSigning = Properties().apply {
    val f = File(storeposKeyDir, "storepos-android.properties")
    if (f.exists()) f.inputStream().use { load(it) }
}
val storeposHasKey =
    listOf("storeFile", "keyAlias", "storePassword", "keyPassword").all { storeposSigning.getProperty(it) != null } &&
    File(storeposKeyDir, storeposSigning.getProperty("storeFile")).exists()

android {
    compileSdk = 37
    namespace = "com.storepos.app"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = if (storeposTestApp) "com.storepos.app.test" else "com.storepos.app"
        // The app's name on the tablet (was in res/values/strings.xml).
        resValue("string", "app_name", storeposAppName)
        resValue("string", "main_activity_title", storeposAppName)
        minSdk = 24
        targetSdk = 37
        versionCode = storeposVersionCode
        versionName = storeposVersion
    }
    signingConfigs {
        if (storeposHasKey) {
            create("storepos") {
                storeFile = File(storeposKeyDir, storeposSigning.getProperty("storeFile"))
                storePassword = storeposSigning.getProperty("storePassword")
                keyAlias = storeposSigning.getProperty("keyAlias")
                keyPassword = storeposSigning.getProperty("keyPassword")
            }
        }
    }
    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            if (storeposHasKey) signingConfig = signingConfigs.getByName("storepos")
            optimization {
               enable = true
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    buildFeatures {
        buildConfig = true
        // Needed for the resValue app names above (Store POS / Store POS TEST).
        resValues = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

// A release build without the key stops here with a plain message, instead of quietly
// making an unsigned app that no tablet would install (same rule as the PC release).
gradle.taskGraph.whenReady {
    if (!storeposHasKey && allTasks.any { it.name.contains("Release") }) {
        throw GradleException(
            "The Android signing key was not found in ${storeposKeyDir}. Copy the StorePOS-keys " +
            "folder back from its USB backup (see docs/release-checklist.md), then build again."
        )
    }
}

apply(from = file("tauri.build.gradle.kts"))
