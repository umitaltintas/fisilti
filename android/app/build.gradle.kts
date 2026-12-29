import java.net.URI
import java.security.MessageDigest
import java.util.Properties
import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

// The signing key is outside the repository; without it, release builds use
// the debug key and cannot update an installed release.
val signing = Properties().apply {
    val file = File(System.getProperty("user.home"), ".fisilti-signing/android.properties")
    if (file.exists()) file.inputStream().use(::load)
}

// `-Pemulator`: the release build for the emulator (x86_64) instead of phones.
val releaseAbi = if (providers.gradleProperty("emulator").isPresent) {
    "x86_64" to "x86_64-linux-android"
} else {
    "arm64-v8a" to "aarch64-linux-android"
}

android {
    namespace = "com.umitaltintas.fisilti"
    compileSdk = 37
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "com.umitaltintas.fisilti"
        minSdk = 28
        targetSdk = 36
        versionCode = 2
        versionName = "0.2.0"
    }
    signingConfigs {
        if (signing.isNotEmpty()) {
            create("release") {
                storeFile = file(signing.getProperty("storeFile"))
                storePassword = signing.getProperty("storePassword")
                keyAlias = signing.getProperty("keyAlias")
                keyPassword = signing.getProperty("storePassword")
            }
        }
    }
    // Only devices the engine is built for can install the app.
    buildTypes {
        debug {
            ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
        }
        release {
            ndk { abiFilters += releaseAbi.first }
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
            signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug")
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
    // Read straight from the APK by the engine.
    androidResources { noCompress += listOf("tzf.bin", "onnx.bin") }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.06.01"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.13.1")
    implementation("androidx.customview:customview:1.2.0")
    implementation("androidx.core:core-ktx:1.18.0")
}

/** TinyASR for Turkish, from the same pinned commit as the desktop app
 * (`managers/model/multi_file.rs`). */
abstract class ModelAssets : DefaultTask() {
    @get:Input
    abstract val files: MapProperty<String, String>

    /** What the keys mean (engine/typing/data/build.py). */
    @get:InputFile
    abstract val typing: RegularFileProperty

    @get:InputFile
    abstract val developerTerms: RegularFileProperty

    /** Survives `clean`. */
    @get:Internal
    abstract val cache: DirectoryProperty

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @TaskAction
    fun run() {
        for ((name, sha) in files.get()) {
            val kept = cache.file(name).get().asFile
            if (!kept.exists() || digest(kept.readBytes()) != sha) {
                kept.parentFile.mkdirs()
                val bytes = URI("$BASE/$name").toURL().openStream().use { it.readBytes() }
                check(digest(bytes) == sha) { "$name does not match its checksum" }
                kept.writeBytes(bytes)
            }
            // The packager would unpack a file called .gz.
            kept.copyTo(output.file(name.removeSuffix(".gz") + ".bin").get().asFile, overwrite = true)
        }
        typing.get().asFile.copyTo(output.file("typing.bin").get().asFile, overwrite = true)
        val terms = Regex("^ {2}\"(.+)\",$", RegexOption.MULTILINE)
            .findAll(developerTerms.get().asFile.readText()).map { it.groupValues[1] }.toList()
        check(terms.size > 50) { "developerTerms.ts has another shape now" }
        output.file("developer_terms.txt").get().asFile.writeText(terms.joinToString("\n"))
    }

    private fun digest(bytes: ByteArray) =
        MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }

    private companion object {
        const val BASE =
            "https://huggingface.co/TelegramMessenger/TinyASR/resolve/72d3693c9cebc8e41cdcf687e4d3c7f7dab0c92e/models"
    }
}

/** android/engine for each processor type. */
abstract class CargoBuild @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:InputFiles
    abstract val sources: ConfigurableFileCollection

    /** ABI to Rust target. */
    @get:Input
    abstract val targets: MapProperty<String, String>

    @get:Internal
    abstract val crate: DirectoryProperty

    @get:Internal
    abstract val ndk: DirectoryProperty

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @TaskAction
    fun run() {
        val host = if (System.getProperty("os.name").startsWith("Mac")) "darwin-x86_64" else "linux-x86_64"
        for ((abi, target) in targets.get()) {
            val clang = ndk.file("toolchains/llvm/prebuilt/$host/bin/${target}28-clang").get().asFile.path
            exec.exec {
                workingDir = crate.get().asFile
                environment("CARGO_TARGET_${target.uppercase().replace('-', '_')}_LINKER", clang)
                environment("CC_${target.replace('-', '_')}", clang)
                environment("CXX_${target.replace('-', '_')}", "$clang++")
                environment("AR_${target.replace('-', '_')}", File(clang).resolveSibling("llvm-ar").path)
                // Phones with 16 KB memory pages.
                environment("RUSTFLAGS", "-C link-arg=-Wl,-z,max-page-size=16384")
                commandLine("cargo", "build", "--release", "--locked", "--target", target)
            }
            crate.file("target/$target/release/libfisilti.so").get().asFile
                .copyTo(output.file("$abi/libfisilti.so").get().asFile, overwrite = true)
            // ONNX Runtime is C++.
            ndk.file("toolchains/llvm/prebuilt/$host/sysroot/usr/lib/$target/libc++_shared.so").get().asFile
                .copyTo(output.file("$abi/libc++_shared.so").get().asFile, overwrite = true)
        }
    }
}

val modelAssets = tasks.register<ModelAssets>("modelAssets") {
    files.set(
        mapOf(
            "tr-az.tzf.gz" to "8c24de3262e4615cb0734a32be7ebf9e48eaddf60d9a9bfd4f95d16bb0691a78",
            "silero_vad.onnx.gz" to "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13",
        )
    )
    typing.set(rootProject.file("../engine/typing/data/typing.bin"))
    developerTerms.set(rootProject.file("../src/lib/developerTerms.ts"))
    cache.set(rootProject.layout.projectDirectory.dir("model"))
}

androidComponents {
    onVariants { variant ->
        val cargo = tasks.register<CargoBuild>("cargoBuild${variant.name.replaceFirstChar(Char::uppercase)}") {
            // The emulator is x86_64.
            targets.set(
                if (variant.buildType == "debug") {
                    mapOf("arm64-v8a" to "aarch64-linux-android", "x86_64" to "x86_64-linux-android")
                } else {
                    mapOf(releaseAbi)
                }
            )
            crate.set(rootProject.layout.projectDirectory.dir("engine"))
            ndk.set(androidComponents.sdkComponents.ndkDirectory)
            sources.from(
                rootProject.fileTree("engine") { include("src/**", "Cargo.*") },
                rootProject.fileTree("../engine") { include("src/**", "typing/src/**", "**/Cargo.toml"); exclude("**/target/**") },
                rootProject.fileTree("../src-tauri/vendor/tinyasr"),
                rootProject.fileTree("../src-tauri/vendor/transcribe-rs") { include("src/**", "Cargo.toml") },
                rootProject.file("../src-tauri/src/audio_toolkit/turkish_terms.rs"),
                rootProject.file("../src-tauri/src/audio_toolkit/data/tr_words.txt"),
            )
        }
        variant.sources.jniLibs?.addGeneratedSourceDirectory(cargo, CargoBuild::output)
        variant.sources.assets?.addGeneratedSourceDirectory(modelAssets, ModelAssets::output)
    }
}
