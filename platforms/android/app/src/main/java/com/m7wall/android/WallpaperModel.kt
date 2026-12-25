package com.m7wall.android

enum class WallpaperKind(val label: String) {
    BUILTIN("Built-in"),
    SHADER("Shader"),
    VIDEO("Video");

    val isShader: Boolean
        get() = this == BUILTIN || this == SHADER
}

enum class FpsMode(val label: String, val capHz: Int) {
    AUTO("Auto (Smart 30/60)", 60),
    THIRTY("30 FPS (Battery Saver)", 30),
    SIXTY("60 FPS (Smooth)", 60),
}

enum class ScalingMode(val label: String) {
    FILL("Fill"),
    FIT("Fit"),
    STRETCH("Stretch"),
}

data class WallpaperItem(
    val id: String,
    val title: String,
    val kind: WallpaperKind,
    val uri: String? = null,
    val localPath: String? = null,
    val thumbPath: String? = null,
    val assetName: String? = null,
    val favorite: Boolean = false,
    val rotationDegrees: Int = 0,
) {
    fun playbackSource(): String? = localPath?.takeIf { it.isNotBlank() } ?: uri
}

data class AppConfig(
    val currentId: String = "ronin_storm",
    val fpsMode: FpsMode = FpsMode.AUTO,
    val scalingMode: ScalingMode = ScalingMode.FILL,
    val shaderSpeed: Float = 1.0f,
    val tintColor: Int = 0xFFFFFFFF.toInt(),
    val pauseOnBatterySaver: Boolean = true,
    val autoUpdate: Boolean = true,
    val diagnosticsEnabled: Boolean = false,
    val diagnosticsPromptShown: Boolean = false,
    val library: List<WallpaperItem> = builtinWallpapers(),
) {
    fun activeWallpaper(): WallpaperItem {
        return library.firstOrNull { it.id == currentId } ?: builtinWallpapers().first()
    }
}

fun builtinWallpapers(): List<WallpaperItem> = listOf(
    WallpaperItem(
        id = "ronin_storm",
        title = "Ronin Storm",
        kind = WallpaperKind.BUILTIN,
        assetName = "shaders/ronin_storm.frag",
    ),
    WallpaperItem(
        id = "void_singularity",
        title = "Void Singularity",
        kind = WallpaperKind.BUILTIN,
        assetName = "shaders/void_singularity.frag",
    ),
    WallpaperItem(
        id = "koi_eclipse",
        title = "Koi Eclipse",
        kind = WallpaperKind.BUILTIN,
        assetName = "shaders/koi_eclipse.frag",
    ),
)
