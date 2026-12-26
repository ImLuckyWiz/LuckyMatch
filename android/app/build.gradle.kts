plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

val workspaceVersion: String = run {
    val overrideProp = providers.gradleProperty("luckymatchVersion").orNull?.trim()
    if (!overrideProp.isNullOrEmpty()) return@run overrideProp

    val cargoToml = rootProject.file("../Cargo.toml")
    if (cargoToml.exists()) {
        var inWorkspacePackage = false
        for (rawLine in cargoToml.readLines()) {
            val line = rawLine.trim()
            if (line.startsWith("[")) {
                inWorkspacePackage = line == "[workspace.package]"
            } else if (inWorkspacePackage) {
                val match = Regex("""^version\s*=\s*"([^"]+)"""").find(line)
                if (match != null) return@run match.groupValues[1]
            }
        }
    }
    error("Could not determine workspace version from ../Cargo.toml")
}

android {
    namespace = "com.luckymatch.app"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.luckymatch.app"
        minSdk = 26
        targetSdk = 35
        versionCode = 10
        versionName = workspaceVersion
    }

    signingConfigs {
        val keystorePath = System.getenv("ANDROID_KEYSTORE_PATH")
        if (!keystorePath.isNullOrBlank() && file(keystorePath).exists()) {
            create("release") {
                storeFile = file(keystorePath)
                storePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("ANDROID_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            signingConfig = signingConfigs.findByName("release")
            isMinifyEnabled = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    packaging {
        jniLibs {
            useLegacyPackaging = false
        }
    }
}

dependencies {
    implementation("net.java.dev.jna:jna:5.17.0@aar")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")

    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.7")
    implementation("androidx.activity:activity-compose:1.10.0")

    val composeBom = platform("androidx.compose:compose-bom:2025.02.00")
    implementation(composeBom)
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")

    implementation("io.coil-kt:coil-compose:2.7.0")
    implementation("androidx.palette:palette-ktx:1.0.0")

    testImplementation("junit:junit:4.13.2")
}
