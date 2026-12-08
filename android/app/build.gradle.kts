import java.util.zip.ZipFile
plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.serialization)
    alias(libs.plugins.compose.compiler)
}

val releaseKeystore: File? =
    System.getenv("WHELK_KEYSTORE_PATH")?.takeIf { it.isNotBlank() }?.let(::File)

val buildNumber: Int =
    providers
        .environmentVariable("WHELK_CI_BUILD")
        .orElse(
            providers
                .exec {
                    commandLine("python3", rootDir.resolve("../scripts/train.py").path, "build-number")
                    isIgnoreExitValue = true
                }.standardOutput.asText,
        ).map { it.trim().toIntOrNull() ?: 1 }
        .getOrElse(1)

android {
    namespace = "app.whelk"
    compileSdk = 36

    defaultConfig {
        applicationId = "app.whelk.Whelk"
        minSdk = 26
        targetSdk = 36
        versionCode = buildNumber
        versionName = "2026.11.2"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        testOptions.unitTests.isReturnDefaultValues = true
        buildConfigField("boolean", "ALLOW_RESET", "true")
        buildConfigField("boolean", "ALLOW_SEED", "true")

        ndk {
            abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86_64")
        }
    }

    flavorDimensions += "distribution"
    productFlavors {
        create("play") {
            dimension = "distribution"
            buildConfigField("boolean", "HAS_NANO_TIER", "true")
        }
        create("foss") {
            dimension = "distribution"
            buildConfigField("boolean", "HAS_NANO_TIER", "false")
            versionNameSuffix = "-foss"
        }
    }

    signingConfigs {
        create("release") {
            releaseKeystore?.let { keystore ->
                storeFile = keystore
                storePassword = System.getenv("WHELK_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("WHELK_KEY_ALIAS")
                keyPassword = System.getenv("WHELK_KEY_PASSWORD")
            }
            enableV1Signing = false
            enableV2Signing = true
            enableV3Signing = true
        }
    }

    buildTypes {
        release {
            signingConfig = if (releaseKeystore != null) signingConfigs.getByName("release") else null
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            buildConfigField("boolean", "ALLOW_RESET", "false")
            buildConfigField("boolean", "ALLOW_SEED", "false")
        }
        create("benchmark") {
            initWith(getByName("release"))
            signingConfig = signingConfigs.getByName("debug")
            matchingFallbacks += listOf("release")
            buildConfigField("boolean", "ALLOW_SEED", "true")
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        resources.excludes += "/META-INF/{AL2.0,LGPL2.1}"
    }

    sourceSets {
        getByName("androidTest") {
            assets.directories += "../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire"
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

val copyBrandFonts by tasks.registering(Copy::class) {
    from(rootProject.layout.projectDirectory.dir("../Whelk/Resources/Fonts")) {
        include(
            "Fraunces72pt-Light.ttf",
            "Fraunces72pt-Regular.ttf",
            "Inter-Regular.ttf",
            "Inter-Medium.ttf",
            "Inter-SemiBold.ttf",
            "Inter-Bold.ttf",
        )
        rename("Fraunces72pt-Light.ttf", "fraunces_light.ttf")
        rename("Fraunces72pt-Regular.ttf", "fraunces_regular.ttf")
        rename("Inter-Regular.ttf", "inter_regular.ttf")
        rename("Inter-Medium.ttf", "inter_medium.ttf")
        rename("Inter-SemiBold.ttf", "inter_semibold.ttf")
        rename("Inter-Bold.ttf", "inter_bold.ttf")
    }
    into(layout.projectDirectory.dir("src/main/res/font"))
}

tasks.named("preBuild") { dependsOn(copyBrandFonts) }

tasks.withType<Test>().configureEach {
    dependsOn(":core:buildWhelkCoreHost")
    systemProperty(
        "jna.library.path",
        (
            System.getenv("CARGO_TARGET_DIR")?.let { file(it).resolve("debug") }
                ?: rootProject.layout.projectDirectory
                    .dir("../target/debug")
                    .asFile
        ).absolutePath,
    )
}

dependencies {
    implementation(project(":core"))
    implementation(libs.wireguard.tunnel)

    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.ui.graphics)
    implementation(libs.compose.ui.tooling.preview)
    implementation(libs.compose.material3)
    implementation(libs.compose.material.icons.core)
    debugImplementation(libs.compose.ui.tooling)

    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.window)
    implementation(libs.androidx.window.core)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.work.runtime)
    implementation(libs.androidx.navigation.compose)
    implementation(libs.kotlinx.coroutines.android)

    implementation(libs.zxing.cpp) {
        exclude(group = "com.google.auto.value")
    }

    "playImplementation"(libs.mlkit.genai.prompt)

    testImplementation(libs.junit)
    testImplementation(libs.jna)
    androidTestImplementation(libs.androidx.test.junit)
    androidTestImplementation(libs.androidx.test.espresso.core)
    androidTestImplementation(platform(libs.compose.bom))
    androidTestImplementation(libs.compose.ui.test.junit4)
    androidTestImplementation(libs.compose.ui.test.accessibility)
    debugImplementation(libs.compose.ui.test.manifest)
}

val bundleOutputDir = layout.buildDirectory.dir("outputs/bundle")

tasks.matching { it.name.startsWith("bundle") && it.name.endsWith("Release") }.configureEach {
    val variant = name.removePrefix("bundle").replaceFirstChar { it.lowercase() }
    val onCI = System.getenv("CI") != null
    val outputDir = bundleOutputDir.map { it.dir(variant) }
    val configuredKeystore = System.getenv("WHELK_KEYSTORE_PATH")
    doLast {
        val bundles =
            outputDir
                .get()
                .asFile
                .walkTopDown()
                .filter { it.extension == "aab" }
                .toList()
        bundles.forEach { bundle ->
            val signed =
                ZipFile(bundle).use { archive ->
                    archive.entries().asSequence().any {
                        it.name.startsWith("META-INF/") &&
                            (it.name.endsWith(".RSA") || it.name.endsWith(".DSA") || it.name.endsWith(".EC"))
                    }
                }
            if (signed) return@forEach
            val explanation =
                buildString {
                    appendLine("${bundle.name} is unsigned, and Play will refuse it.")
                    appendLine("Set the signing environment before building a bundle:")
                    appendLine("  WHELK_KEYSTORE_PATH=/absolute/path/to/whelk-upload.jks \\")
                    appendLine("  WHELK_KEYSTORE_PASSWORD=… WHELK_KEY_ALIAS=… WHELK_KEY_PASSWORD=… \\")
                    appendLine("    ./gradlew :app:bundlePlayRelease")
                    append("WHELK_KEYSTORE_PATH is currently ")
                    append(configuredKeystore?.let { "'$it'" } ?: "unset")
                }
            val hasKeystore = !configuredKeystore.isNullOrBlank()
            if (onCI && !hasKeystore) logger.warn("w: $explanation") else error(explanation)
        }
    }
}
