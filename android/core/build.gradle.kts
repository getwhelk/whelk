plugins {
    alias(libs.plugins.android.library)
    alias(libs.plugins.kotlin.serialization)
}

android {
    namespace = "app.whelk.core"
    compileSdk = 36

    defaultConfig {
        minSdk = 26
        testOptions.targetSdk = 36
        testOptions.unitTests.isReturnDefaultValues = true
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        jniLibs.pickFirsts += "**/libjnidispatch.so"
    }

    sourceSets {
        getByName("androidTest") {
            assets.directories += "../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire"
        }
        listOf("debug", "release").forEach { profile ->
            getByName(profile) { jniLibs.directories += "build/jniLibs/$profile" }
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

listOf("debug", "release").forEach { profile ->
    val variant = profile.replaceFirstChar(Char::uppercase)
    val buildWhelkCore =
        tasks.register<Exec>("buildWhelkCore$variant") {
            description = "Compiles whelk-record ($profile) for the Android ABIs into build/jniLibs/$profile."
            group = "build"
            commandLine(
                rootProject.layout.projectDirectory
                    .file("../scripts/build-whelk-core-android.sh")
                    .asFile.absolutePath,
                profile,
            )

            inputs.dir(rootProject.layout.projectDirectory.dir("../whelk-core/src"))
            inputs.file(rootProject.layout.projectDirectory.file("../whelk-core/Cargo.toml"))
            inputs.dir(rootProject.layout.projectDirectory.dir("../whelk-record/src"))
            inputs.file(rootProject.layout.projectDirectory.file("../whelk-record/Cargo.toml"))
            inputs.file(rootProject.layout.projectDirectory.file("../Cargo.lock"))
            outputs.dir(layout.buildDirectory.dir("jniLibs/$profile"))
        }
    tasks.matching { it.name == "pre${variant}Build" }.configureEach { dependsOn(buildWhelkCore) }
}

val hostCoreDir =
    System.getenv("CARGO_TARGET_DIR")?.let { file(it).resolve("debug") }
        ?: rootProject.layout.projectDirectory
            .dir("../target/debug")
            .asFile

val buildWhelkCoreHost by tasks.registering(Exec::class) {
    description = "Compiles whelk-record for the host JVM, for unit tests."
    group = "verification"
    commandLine("cargo", "build", "-p", "whelk-record", "--lib", "--locked")
    workingDir =
        rootProject.layout.projectDirectory
            .file("../whelk-record")
            .asFile

    inputs.dir(rootProject.layout.projectDirectory.dir("../whelk-core/src"))
    inputs.dir(rootProject.layout.projectDirectory.dir("../whelk-record/src"))
    inputs.file(rootProject.layout.projectDirectory.file("../Cargo.lock"))
    outputs.dir(hostCoreDir)
}

tasks.withType<Test>().configureEach {
    dependsOn(buildWhelkCoreHost)
    inputs
        .files(
            rootProject.layout.projectDirectory
                .dir("../WhelkKit/Tests/WhelkKitTests/Fixtures/wire")
                .asFileTree,
        ).withPropertyName("sharedWireFixtures")
        .withPathSensitivity(PathSensitivity.RELATIVE)
    systemProperty(
        "jna.library.path",
        hostCoreDir.absolutePath,
    )
}

dependencies {
    implementation(libs.kotlinx.coroutines.android)
    api(libs.kotlinx.serialization.json)

    api(variantOf(libs.jna) { artifactType("aar") })

    implementation(libs.androidx.datastore.preferences)

    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
    testImplementation(libs.jna)

    androidTestImplementation(libs.androidx.test.junit)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.kotlinx.coroutines.test)
}
