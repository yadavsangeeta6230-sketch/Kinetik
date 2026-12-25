package com.m7wall.android

import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.graphics.Bitmap
import android.media.MediaMetadataRetriever
import android.net.Uri
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.util.concurrent.CopyOnWriteArraySet

class WallpaperStore(private val context: Context) {

    private val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    // Copy-on-write: the engine thread adds/removes listeners while saves notify.
    private val listeners = CopyOnWriteArraySet<() -> Unit>()

    // SharedPreferences listeners are per-process, not per-instance. This is how the
    // running wallpaper engine learns about changes made from MainActivity.
    private val prefListener = SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
        if (key == KEY_CONFIG || key == KEY_APPLY_NONCE) {
            listeners.forEach { it() }
        }
    }

    init {
        prefs.registerOnSharedPreferenceChangeListener(prefListener)
    }

    fun load(): AppConfig {
        val raw = prefs.getString(KEY_CONFIG, null) ?: return AppConfig()
        return pruneMissingFiles(parseConfigJson(raw))
    }

    fun save(config: AppConfig) {
        val sanitized = sanitizeConfig(config)
        // Synchronous commit guarantees M7WallpaperService reads the latest selection immediately.
        prefs.edit().putString(KEY_CONFIG, encodeConfigJson(sanitized)).commit()
    }

    fun close() {
        prefs.unregisterOnSharedPreferenceChangeListener(prefListener)
        listeners.clear()
    }

    // Drops entries whose backed file is gone and that have no fallback URI.
    // Never silently switches the user's active wallpaper unless that entry is truly missing.
    private fun pruneMissingFiles(config: AppConfig): AppConfig {
        val kept = config.library.filter { item ->
            item.kind == WallpaperKind.BUILTIN ||
                !item.uri.isNullOrBlank() ||
                item.localPath?.let { File(it).isFile } == true
        }
        if (kept.size == config.library.size) return config
        val current = if (kept.any { it.id == config.currentId }) {
            config.currentId
        } else {
            kept.firstOrNull { it.kind != WallpaperKind.BUILTIN }?.id ?: "ronin_storm"
        }
        return config.copy(library = kept, currentId = current)
    }

    fun setLastError(error: String?) {
        val clean = error?.let { redactUserText(it) }
        prefs.edit().putString(KEY_LAST_ERROR, clean).apply()
    }

    fun getLastError(): String? = prefs.getString(KEY_LAST_ERROR, null)

    fun setGpuVendor(raw: String?) {
        val normalized = normalizeGpuVendor(raw)
        prefs.edit().putString(KEY_GPU_VENDOR, normalized).apply()
    }

    fun getGpuVendor(): String = prefs.getString(KEY_GPU_VENDOR, "unknown") ?: "unknown"

    data class ApplyReceipt(
        val id: String,
        val nonce: Long,
        val status: String, // "pending", "live", "error"
        val error: String?,
        val updatedAtMs: Long,
    )

    fun requestApply(wallpaperId: String): Long {
        val nonce = System.nanoTime()
        prefs.edit()
            .putString(KEY_APPLY_ID, wallpaperId)
            .putLong(KEY_APPLY_NONCE, nonce)
            .putString(KEY_APPLY_STATUS, "pending")
            .remove(KEY_APPLY_ERROR)
            .putLong(KEY_APPLY_AT_MS, System.currentTimeMillis())
            .commit()
        return nonce
    }

    fun getPendingApply(): Pair<String, Long>? {
        if (prefs.getString(KEY_APPLY_STATUS, null) != "pending") return null
        val id = prefs.getString(KEY_APPLY_ID, null)?.takeIf { it.isNotBlank() } ?: return null
        val nonce = prefs.getLong(KEY_APPLY_NONCE, 0L)
        if (nonce == 0L) return null
        return id to nonce
    }

    fun confirmApplyLive(wallpaperId: String, nonce: Long) {
        if (prefs.getLong(KEY_APPLY_NONCE, 0L) != nonce) return
        if (prefs.getString(KEY_APPLY_ID, null) != wallpaperId) return
        prefs.edit()
            .putString(KEY_APPLY_STATUS, "live")
            .remove(KEY_APPLY_ERROR)
            .putLong(KEY_APPLY_AT_MS, System.currentTimeMillis())
            .commit()
    }

    fun reportApplyFailure(wallpaperId: String, nonce: Long, error: String) {
        if (prefs.getLong(KEY_APPLY_NONCE, 0L) != nonce) return
        if (prefs.getString(KEY_APPLY_ID, null) != wallpaperId) return
        prefs.edit()
            .putString(KEY_APPLY_STATUS, "error")
            .putString(KEY_APPLY_ERROR, redactUserText(error))
            .putLong(KEY_APPLY_AT_MS, System.currentTimeMillis())
            .commit()
    }

    fun getApplyReceipt(): ApplyReceipt? {
        val id = prefs.getString(KEY_APPLY_ID, null)?.takeIf { it.isNotBlank() } ?: return null
        val nonce = prefs.getLong(KEY_APPLY_NONCE, 0L)
        val status = prefs.getString(KEY_APPLY_STATUS, null) ?: return null
        val err = prefs.getString(KEY_APPLY_ERROR, null)
        val at = prefs.getLong(KEY_APPLY_AT_MS, 0L)
        return ApplyReceipt(id, nonce, status, err, at)
    }

    fun addListener(listener: () -> Unit) {
        listeners.add(listener)
    }

    fun removeListener(listener: () -> Unit) {
        listeners.remove(listener)
    }

    fun persistUriPermission(uri: Uri) {
        try {
            val flags = Intent.FLAG_GRANT_READ_URI_PERMISSION
            context.contentResolver.takePersistableUriPermission(uri, flags)
        } catch (_: SecurityException) {
            // transient provider grant; private copy handles reboot persistence
        }
    }

    // Atomic copy into app-private storage so files survive reboots and expired URIs.
    fun copyToPrivateStorage(id: String, uri: Uri, kind: WallpaperKind, displayName: String? = null): String? {
        if (!isValidSafeId(id) || kind == WallpaperKind.BUILTIN) return null
        val maxBytes = if (kind == WallpaperKind.VIDEO) MAX_VIDEO_COPY_BYTES else MAX_SHADER_BYTES
        val ext = safeExtensionFor(kind, displayName)
        val dir = File(context.filesDir, "wallpapers").apply { mkdirs() }
        val target = File(dir, "$id.$ext")
        val tmp = File(dir, "$id.$ext.tmp")
        return try {
            val copied = context.contentResolver.openInputStream(uri)?.use { input ->
                FileOutputStream(tmp).use { output ->
                    val buf = ByteArray(64 * 1024)
                    var total = 0L
                    while (true) {
                        val n = input.read(buf)
                        if (n <= 0) break
                        total += n
                        if (total > maxBytes) {
                            return@use -1L
                        }
                        output.write(buf, 0, n)
                    }
                    output.fd.sync()
                    total
                }
            } ?: return null
            if (copied <= 0L) {
                tmp.delete()
                return null
            }
            if (target.exists()) target.delete()
            if (!tmp.renameTo(target)) {
                tmp.delete()
                return null
            }
            target.absolutePath
        } catch (_: Exception) {
            tmp.delete()
            null
        }
    }

    fun generateVideoThumbnail(id: String, sourcePathOrUri: String): String? {
        if (!isValidSafeId(id)) return null
        val dir = File(context.filesDir, "thumbs").apply { mkdirs() }
        val out = File(dir, "$id.jpg")
        val retriever = MediaMetadataRetriever()
        return try {
            if (sourcePathOrUri.startsWith("content://")) {
                retriever.setDataSource(context, Uri.parse(sourcePathOrUri))
            } else {
                retriever.setDataSource(sourcePathOrUri)
            }
            // First keyframe is often black; grab a frame from the first third instead.
            val durationMs = retriever
                .extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)
                ?.toLongOrNull() ?: 0L
            val atMs = if (durationMs > 3_000L) minOf(durationMs / 3, 3_000L) else 500L
            val raw = retriever.getFrameAtTime(atMs * 1_000L, MediaMetadataRetriever.OPTION_CLOSEST)
                ?: return null
            val scaled = Bitmap.createScaledBitmap(raw, 320, 180, true)
            if (scaled != raw) raw.recycle()
            FileOutputStream(out).use { stream ->
                scaled.compress(Bitmap.CompressFormat.JPEG, 82, stream)
            }
            scaled.recycle()
            out.absolutePath
        } catch (_: Exception) {
            out.delete()
            null
        } finally {
            runCatching { retriever.release() }
        }
    }

    fun deleteItemFiles(item: WallpaperItem) {
        item.localPath?.let { path ->
            runCatching {
                val f = File(path)
                if (f.canonicalPath.startsWith(context.filesDir.canonicalPath)) f.delete()
            }
        }
        item.thumbPath?.let { path ->
            runCatching {
                val f = File(path)
                if (f.canonicalPath.startsWith(context.filesDir.canonicalPath)) f.delete()
            }
        }
        if (isValidSafeId(item.id)) {
            runCatching {
                val preview = File(context.filesDir, "previews/${item.id}.png")
                if (preview.canonicalPath.startsWith(context.filesDir.canonicalPath)) preview.delete()
            }
        }
    }

    fun readShaderText(item: WallpaperItem): String? {
        return try {
            when (item.kind) {
                WallpaperKind.BUILTIN -> {
                    val asset = item.assetName ?: return null
                    context.assets.open(asset).bufferedReader().use { it.readText() }
                }
                WallpaperKind.SHADER -> {
                    val local = item.localPath?.let { File(it) }
                    if (local != null && local.isFile && local.length() <= MAX_SHADER_BYTES) {
                        return local.readText(Charsets.UTF_8)
                    }
                    val uri = item.uri?.let { Uri.parse(it) } ?: return null
                    context.contentResolver.openInputStream(uri)?.use { stream ->
                        val bytes = stream.readBytes()
                        if (bytes.size > MAX_SHADER_BYTES) null else bytes.toString(Charsets.UTF_8)
                    }
                }
                WallpaperKind.VIDEO -> null
            }
        } catch (_: Exception) {
            null
        }
    }

    fun buildRedactedReport(config: AppConfig, lastError: String?): String {
        val err = (lastError ?: getLastError())?.let { redactUserText(it) } ?: "none"
        val lastCrash = CrashRecorder.read(context)?.optString("message")?.takeIf { it.isNotBlank() }
            ?.let { redactUserText(it) }
            ?: "none"
        return buildString {
            appendLine("M7Wallpaper Android Diagnostic Report")
            appendLine("=====================================")
            appendLine("App Version : v${BuildConfig.VERSION_NAME}")
            appendLine("Android API : ${android.os.Build.VERSION.SDK_INT}")
            appendLine("Device ABI  : ${android.os.Build.SUPPORTED_ABIS.firstOrNull() ?: "unknown"}")
            appendLine("GPU Vendor  : ${getGpuVendor()}")
            appendLine(
                "Settings    : fps=${config.fpsMode}, scaling=${config.scalingMode}, " +
                    "batteryPause=${config.pauseOnBatterySaver}"
            )
            appendLine("Library     : ${config.library.size} items")
            appendLine("Last Error  : $err")
            appendLine("Last Crash  : $lastCrash")
        }
    }

    companion object {
        private const val PREFS_NAME = "m7wall_prefs"
        private const val KEY_CONFIG = "config_v1"
        private const val KEY_LAST_ERROR = "last_error_v1"
        private const val KEY_GPU_VENDOR = "gpu_vendor_v1"
        private const val KEY_APPLY_ID = "apply_id_v1"
        private const val KEY_APPLY_NONCE = "apply_nonce_v1"
        private const val KEY_APPLY_STATUS = "apply_status_v1"
        private const val KEY_APPLY_ERROR = "apply_error_v1"
        private const val KEY_APPLY_AT_MS = "apply_at_ms_v1"
        private const val MAX_SHADER_BYTES = 2 * 1024 * 1024L
        private const val MAX_VIDEO_COPY_BYTES = 250 * 1024 * 1024L

        fun safeExtensionFor(kind: WallpaperKind, displayName: String?): String {
            val raw = displayName?.substringAfterLast('.', "")?.lowercase().orEmpty()
            return when (kind) {
                WallpaperKind.VIDEO -> when (raw) {
                    "mp4", "webm", "mkv", "mov", "m4v" -> raw
                    else -> "mp4"
                }
                WallpaperKind.SHADER -> when (raw) {
                    "frag", "glsl" -> raw
                    else -> "frag"
                }
                WallpaperKind.BUILTIN -> "frag"
            }
        }

        fun normalizeGpuVendor(raw: String?): String {
            val lower = raw?.lowercase().orEmpty()
            return when {
                lower.contains("qualcomm") || lower.contains("adreno") -> "qualcomm"
                lower.contains("arm") || lower.contains("mali") -> "arm_mali"
                lower.contains("nvidia") -> "nvidia"
                lower.contains("amd") || lower.contains("radeon") -> "amd"
                lower.contains("intel") -> "intel"
                lower.contains("swiftshader") || lower.contains("llvmpipe") || lower.contains("software") -> "software"
                lower.isBlank() -> "unknown"
                else -> "other"
            }
        }

        fun resolveTargetMaxLongSide(displayW: Int, displayH: Int, isLowEnd: Boolean): Int {
            val screenLong = maxOf(displayW, displayH).coerceAtLeast(640)
            val ceiling = if (isLowEnd) 1280 else 1920
            return minOf(screenLong, ceiling).coerceAtLeast(640)
        }

        fun shouldOptimizeVideo(
            srcW: Int,
            srcH: Int,
            maxLongSide: Int,
            isLowEnd: Boolean,
            fps: Float,
        ): Boolean {
            val longSide = maxOf(srcW, srcH)
            return longSide > maxLongSide || (isLowEnd && fps > 35f)
        }

        fun computeVideoCapDimensions(srcW: Int, srcH: Int, maxLongSide: Int): Pair<Int, Int> {
            val safeW = srcW.coerceAtLeast(2)
            val safeH = srcH.coerceAtLeast(2)
            val longSide = maxOf(safeW, safeH)
            val scale = if (longSide > maxLongSide) maxLongSide.toDouble() / longSide.toDouble() else 1.0
            var outW = (safeW * scale).toInt().coerceAtLeast(2)
            var outH = (safeH * scale).toInt().coerceAtLeast(2)
            // H.264 encoders require even dimensions.
            if (outW % 2 != 0) outW -= 1
            if (outH % 2 != 0) outH -= 1
            return outW.coerceAtLeast(2) to outH.coerceAtLeast(2)
        }

        fun isValidSafeId(id: String): Boolean {
            return id.isNotEmpty() && id.length <= 128 &&
                id.all { it.isLetterOrDigit() || it == '-' || it == '_' }
        }

        fun redactUserText(raw: String): String {
            var text = raw.replace(Regex("[\\u0000-\\u001F\\u007F]"), " ")
            text = text.replace(Regex("content://\\S+"), "<uri>")
            text = text.replace(Regex("file://\\S+"), "<uri>")
            text = text.replace(Regex("/(storage|data|sdcard|mnt)/\\S+"), "<path>")
            text = text.replace(
                Regex("\\b\\S+\\.(mp4|webm|mkv|frag|glsl|wgsl|png|jpg)\\b", RegexOption.IGNORE_CASE),
                "<file>"
            )
            return text.trim().ifEmpty { "unspecified error" }.take(400)
        }

        private val LEGACY_BUILTIN_IDS = setOf(
            "anime_multiverse",
            "nebula_drift",
            "synthwave_grid",
        )

        fun sanitizeConfig(config: AppConfig): AppConfig {
            val builtins = builtinWallpapers()
            val cleaned = config.library.filter { item ->
                !(item.kind == WallpaperKind.BUILTIN && item.id in LEGACY_BUILTIN_IDS) &&
                    isValidSafeId(item.id) &&
                    item.title.trim().isNotEmpty() &&
                    (item.kind == WallpaperKind.BUILTIN ||
                        !item.localPath.isNullOrBlank() ||
                        !item.uri.isNullOrBlank())
            }.map { item ->
                item.copy(title = item.title.trim().take(80))
            }.toMutableList()

            for (b in builtins) {
                if (cleaned.none { it.id == b.id }) {
                    cleaned.add(0, b)
                }
            }
            val safeCurrent = if (cleaned.any { it.id == config.currentId }) {
                config.currentId
            } else {
                builtins.first().id
            }
            return config.copy(
                currentId = safeCurrent,
                shaderSpeed = if (config.shaderSpeed.isFinite()) {
                    config.shaderSpeed.coerceIn(0.1f, 3.0f)
                } else 1.0f,
                library = cleaned,
            )
        }

        fun encodeConfigJson(config: AppConfig): String {
            val arr = JSONArray()
            for (item in config.library) {
                val obj = JSONObject()
                    .put("id", item.id)
                    .put("title", item.title)
                    .put("kind", item.kind.name)
                    .put("favorite", item.favorite)
                    .put("rotationDegrees", item.rotationDegrees)
                if (item.uri != null) obj.put("uri", item.uri)
                if (item.localPath != null) obj.put("localPath", item.localPath)
                if (item.thumbPath != null) obj.put("thumbPath", item.thumbPath)
                if (item.assetName != null) obj.put("assetName", item.assetName)
                arr.put(obj)
            }
            return JSONObject()
                .put("currentId", config.currentId)
                .put("fpsMode", config.fpsMode.name)
                .put("scalingMode", config.scalingMode.name)
                .put("shaderSpeed", config.shaderSpeed.toDouble())
                .put("tintColor", config.tintColor)
                .put("pauseOnBatterySaver", config.pauseOnBatterySaver)
                .put("autoUpdate", config.autoUpdate)
                .put("diagnosticsEnabled", config.diagnosticsEnabled)
                .put("diagnosticsPromptShown", config.diagnosticsPromptShown)
                .put("library", arr)
                .toString()
        }

        fun parseConfigJson(raw: String): AppConfig {
            return try {
                val root = JSONObject(raw)
                val items = mutableListOf<WallpaperItem>()
                val arr = root.optJSONArray("library") ?: JSONArray()
                for (i in 0 until arr.length()) {
                    val obj = arr.optJSONObject(i) ?: continue
                    val id = obj.optString("id", "")
                    val title = obj.optString("title", "")
                    val kind = runCatching {
                        WallpaperKind.valueOf(obj.optString("kind", "BUILTIN"))
                    }.getOrDefault(WallpaperKind.BUILTIN)
                    val uri = obj.optString("uri", "").ifBlank { null }
                    val localPath = obj.optString("localPath", "").ifBlank { null }
                    val thumbPath = obj.optString("thumbPath", "").ifBlank { null }
                    val asset = obj.optString("assetName", "").ifBlank { null }
                    val fav = obj.optBoolean("favorite", false)
                    val rot = obj.optInt("rotationDegrees", 0)
                    items.add(WallpaperItem(id, title, kind, uri, localPath, thumbPath, asset, fav, rot))
                }
                sanitizeConfig(
                    AppConfig(
                        currentId = root.optString("currentId", "ronin_storm"),
                        fpsMode = runCatching {
                            FpsMode.valueOf(root.optString("fpsMode", "AUTO"))
                        }.getOrDefault(FpsMode.AUTO),
                        scalingMode = runCatching {
                            ScalingMode.valueOf(root.optString("scalingMode", "FILL"))
                        }.getOrDefault(ScalingMode.FILL),
                        shaderSpeed = root.optDouble("shaderSpeed", 1.0).toFloat(),
                        tintColor = root.optInt("tintColor", 0xFFFFFFFF.toInt()),
                        pauseOnBatterySaver = root.optBoolean("pauseOnBatterySaver", true),
                        autoUpdate = root.optBoolean("autoUpdate", true),
                        diagnosticsEnabled = root.optBoolean("diagnosticsEnabled", false),
                        diagnosticsPromptShown = root.optBoolean("diagnosticsPromptShown", false),
                        library = items,
                    )
                )
            } catch (_: Exception) {
                AppConfig()
            }
        }

        fun computeGeometry(
            viewW: Int,
            viewH: Int,
            mediaW: Int,
            mediaH: Int,
            scaling: ScalingMode,
        ): Pair<Float, Float> {
            val vw = viewW.coerceAtLeast(1).toFloat()
            val vh = viewH.coerceAtLeast(1).toFloat()
            val mw = mediaW.coerceAtLeast(1).toFloat()
            val mh = mediaH.coerceAtLeast(1).toFloat()
            val viewAspect = vw / vh
            val mediaAspect = mw / mh
            return when (scaling) {
                ScalingMode.STRETCH -> 1.0f to 1.0f
                ScalingMode.FILL -> if (viewAspect > mediaAspect) {
                    1.0f to (mediaAspect / viewAspect)
                } else {
                    (viewAspect / mediaAspect) to 1.0f
                }
                ScalingMode.FIT -> if (viewAspect > mediaAspect) {
                    (viewAspect / mediaAspect) to 1.0f
                } else {
                    1.0f to (mediaAspect / viewAspect)
                }
            }
        }
    }
}
