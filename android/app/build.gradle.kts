plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "dev.megumii.icyteru.nativeapp"
    compileSdk = 35

    defaultConfig {
        applicationId = "dev.megumii.icyteru.nativeapp"
        minSdk = 26
        targetSdk = 35
        versionCode = System.getenv("ICYTERU_NATIVE_CODE")?.toInt() ?: 1
        versionName = System.getenv("ICYTERU_NATIVE_VERSION") ?: "0.0.1"

        ndk {
            abiFilters += listOf("arm64-v8a")
        }
    }

    // The key of the main app. Android only updates an app signed with the same one.
    val keystore = System.getenv("ANDROID_KEYSTORE_PATH")
    signingConfigs {
        if (keystore != null) {
            create("release") {
                storeFile = file(keystore)
                storePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("ANDROID_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("release")
        }
        debug {
            isDebuggable = true
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    packaging {
        jniLibs {
            // Unpacked, so that the host of interactive artifacts can be started (host.c).
            useLegacyPackaging = true
        }
    }
}

dependencies {
    implementation("androidx.core:core-ktx:1.15.0")
}
