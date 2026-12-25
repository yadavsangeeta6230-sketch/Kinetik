package com.m7wall.android

import android.content.Context
import android.content.SharedPreferences
import android.os.Build
import org.json.JSONArray
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.security.SecureRandom
import javax.net.ssl.HttpsURLConnection

// Opt-in (default OFF) diagnostics + GitHub release checker (HTTPS only).
object DiagnosticsClient {

    private const val TELEMETRY_HOST = "firestore.googleapis.com"
    private const val PROJECT_ID = "gen-lang-client-0098076593"
    private const val DATABASE_ID = "ai-studio-m7wall-c805aa1d-496c-4277-bc4b-68d054047366"
    private const val APP_VERSION = BuildConfig.VERSION_NAME
    private const val PREFS = "m7wall_diag"

    fun isTrustedTelemetryUrl(url: String): Boolean {
        val parsed = runCatching { URL(url) }.getOrNull() ?: return false
        if (!parsed.protocol.equals("https", ignoreCase = true)) return false
        if (parsed.userInfo != null) return false
        val port = parsed.port
        if (port != -1 && port != 443) return false
        return parsed.host.equals(TELEMETRY_HOST, ignoreCase = true)
    }

    fun isTrustedReleaseUrl(url: String): Boolean {
        val parsed = runCatching { URL(url) }.getOrNull() ?: return false
        return parsed.protocol.equals("https", ignoreCase = true) &&
            parsed.userInfo == null &&
            (parsed.port == -1 || parsed.port == 443) &&
            parsed.host.equals("api.github.com", ignoreCase = true)
    }

    fun syncHeartbeatIfEnabled(context: Context, config: AppConfig) {
        if (!config.diagnosticsEnabled) return
        Thread({
            runCatching { sendHeartbeat(context, config) }
        }, "m7wall-diag").start()
    }

    // Uploads the last locally recorded crash once, only when the user opted in.
    fun syncPendingCrashIfEnabled(context: Context, config: AppConfig) {
        if (!config.diagnosticsEnabled) return
        val pending = CrashRecorder.read(context) ?: return
        Thread({
            runCatching {
                if (sendCrash(context, pending)) CrashRecorder.clear(context)
            }
        }, "m7wall-crash-upload").start()
    }

    // Records a redacted wallpaper-apply failure locally and uploads it to the Admin panel if opted in.
    // Note: source MUST stay "android" to satisfy firestore.rules allowlist.
    fun reportApplyFailure(context: Context, config: AppConfig, reason: String) {
        val redacted = WallpaperStore.redactUserText("[apply] $reason").take(400)
        val payload = JSONObject()
            .put("severity", "ERROR")
            .put("message", redacted)
            .put("createdDay", System.currentTimeMillis() / 86_400_000L)
        CrashRecorder.recordPayload(context, payload)
        if (!config.diagnosticsEnabled) return
        val appCtx = context.applicationContext
        Thread({
            runCatching {
                if (sendCrash(appCtx, payload)) CrashRecorder.clear(appCtx)
            }
        }, "m7wall-apply-log").start()
    }

    fun checkLatestRelease(callback: (String?) -> Unit) {
        Thread({
            val tag = runCatching {
                val url = "https://api.github.com/repos/aamir-dev7/M7Wall/releases?per_page=20"
                if (!isTrustedReleaseUrl(url)) return@runCatching null
                val conn = (URL(url).openConnection() as HttpsURLConnection).apply {
                    requestMethod = "GET"
                    instanceFollowRedirects = false
                    connectTimeout = 2500
                    readTimeout = 3500
                    setRequestProperty("Accept", "application/vnd.github+json")
                    setRequestProperty("User-Agent", "M7Wallpaper-Android/$APP_VERSION")
                }
                try {
                    if (conn.responseCode != HttpURLConnection.HTTP_OK) return@runCatching null
                    val body = conn.inputStream.bufferedReader().use { it.readText() }
                    val arr = JSONArray(body)
                    for (i in 0 until arr.length()) {
                        val obj = arr.optJSONObject(i) ?: continue
                        if (obj.optBoolean("draft", false)) continue
                        val t = obj.optString("tag_name", "")
                        if (t.startsWith("android-v")) return@runCatching t
                    }
                    null
                } finally {
                    conn.disconnect()
                }
            }.getOrNull()
            callback(tag)
        }, "m7wall-update-check").start()
    }

    private fun sendHeartbeat(context: Context, config: AppConfig) {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val today = System.currentTimeMillis() / 86_400_000L
        if (prefs.getLong("last_heartbeat_day", -1L) == today) return

        val installHash = ensureInstallHash(prefs)

        val url = "https://$TELEMETRY_HOST/v1/projects/$PROJECT_ID/databases/$DATABASE_ID/documents:commit"
        if (!isTrustedTelemetryUrl(url)) return

        val docId = sha256Hex("${installHash}_$today".toByteArray(Charsets.UTF_8))
        val docName = "projects/$PROJECT_ID/databases/$DATABASE_ID/documents/heartbeats/$docId"
        val hasVideo = config.library.any { it.kind == WallpaperKind.VIDEO }
        val hasShader = config.library.any { it.kind.isShader }
        val dm = context.resources.displayMetrics
        val primaryRes = "${dm.widthPixels}x${dm.heightPixels}"
        val fpsMode = when (config.fpsMode) {
            FpsMode.AUTO -> "auto"
            FpsMode.THIRTY -> "30"
            FpsMode.SIXTY -> "60"
        }
        val scalingMode = when (config.scalingMode) {
            ScalingMode.FILL -> "fill"
            ScalingMode.FIT -> "fit"
            ScalingMode.STRETCH -> "stretch"
        }
        val arch = when (Build.SUPPORTED_ABIS.firstOrNull()?.lowercase()) {
            "arm64-v8a", "aarch64" -> "aarch64"
            "armeabi-v7a", "armeabi", "arm" -> "arm"
            "x86_64" -> "x86_64"
            "x86" -> "x86"
            else -> "unknown"
        }

        val gpuVendor = WallpaperStore.normalizeGpuVendor(
            context.getSharedPreferences("m7wall_prefs", Context.MODE_PRIVATE)
                .getString("gpu_vendor_v1", null)
        )
        val fields = JSONObject()
            .put("install_hash", strVal(installHash))
            .put("platform", strVal("android"))
            .put("version", strVal(APP_VERSION))
            .put("os_family", strVal("Android"))
            .put("os_build", strVal("SDK ${Build.VERSION.SDK_INT}"))
            .put("arch", strVal(arch))
            .put("gpu_vendor", strVal(gpuVendor))
            .put("gpu_backend", strVal("gles"))
            .put("display_count", JSONObject().put("integerValue", "1"))
            .put("primary_res", strVal(primaryRes))
            .put("fps_mode", strVal(fpsMode))
            .put("scaling_mode", strVal(scalingMode))
            .put("audio_reactive", JSONObject().put("booleanValue", false))
            .put("has_video", JSONObject().put("booleanValue", hasVideo))
            .put("has_shader", JSONObject().put("booleanValue", hasShader))

        val write = JSONObject()
            .put("update", JSONObject().put("name", docName).put("fields", fields))
            .put(
                "updateTransforms",
                JSONArray().put(
                    JSONObject()
                        .put("fieldPath", "created_at")
                        .put("setToServerValue", "REQUEST_TIME")
                )
            )
            .put("currentDocument", JSONObject().put("exists", false))

        val payload = JSONObject().put("writes", JSONArray().put(write)).toString()
        val conn = (URL(url).openConnection() as HttpsURLConnection).apply {
            requestMethod = "POST"
            doOutput = true
            instanceFollowRedirects = false
            connectTimeout = 2000
            readTimeout = 3000
            setRequestProperty("Content-Type", "application/json")
        }
        try {
            conn.outputStream.use { it.write(payload.toByteArray(Charsets.UTF_8)) }
            val code = conn.responseCode
            if (code == 200 || code == 409) {
                prefs.edit().putLong("last_heartbeat_day", today).apply()
            }
        } finally {
            conn.disconnect()
        }
    }

    private fun strVal(v: String): JSONObject = JSONObject().put("stringValue", v)

    private fun ensureInstallHash(prefs: SharedPreferences): String {
        val existing = prefs.getString("install_hash", "").orEmpty()
        if (existing.length == 64 && existing.all { it in '0'..'9' || it in 'a'..'f' }) {
            return existing
        }
        val rnd = ByteArray(32)
        SecureRandom().nextBytes(rnd)
        val fresh = sha256Hex(rnd)
        prefs.edit().putString("install_hash", fresh).apply()
        return fresh
    }

    private fun sendCrash(context: Context, pending: JSONObject): Boolean {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val today = System.currentTimeMillis() / 86_400_000L
        val installHash = ensureInstallHash(prefs)
        val severity = when (pending.optString("severity")) {
            "PANIC" -> "PANIC"
            "WARN" -> "WARN"
            else -> "ERROR"
        }
        val message = pending.optString("message").take(400).ifBlank { "unspecified error" }
        val signature = sha256Hex(
            "android|$APP_VERSION|$severity|android|${message.take(80)}".toByteArray(Charsets.UTF_8)
        )
        val docId = sha256Hex(
            "${installHash}_${signature}_$today".toByteArray(Charsets.UTF_8)
        )
        val url = "https://$TELEMETRY_HOST/v1/projects/$PROJECT_ID/databases/$DATABASE_ID/documents:commit"
        if (!isTrustedTelemetryUrl(url)) return false
        val docName = "projects/$PROJECT_ID/databases/$DATABASE_ID/documents/crashes/$docId"
        val gpuVendor = WallpaperStore.normalizeGpuVendor(
            context.getSharedPreferences("m7wall_prefs", Context.MODE_PRIVATE)
                .getString("gpu_vendor_v1", null)
        )
        val fields = JSONObject()
            .put("signature_hash", strVal(signature))
            .put("platform", strVal("android"))
            .put("version", strVal(APP_VERSION))
            .put("severity", strVal(severity))
            .put("source", strVal("android"))
            .put("message", strVal(message))
            .put("os_build", strVal("SDK ${Build.VERSION.SDK_INT}"))
            .put("gpu_vendor", strVal(gpuVendor))
            .put("gpu_backend", strVal("gles"))
            .put("display_count", JSONObject().put("integerValue", "1"))
            .put("status", strVal("open"))
        val write = JSONObject()
            .put("update", JSONObject().put("name", docName).put("fields", fields))
            .put(
                "updateTransforms",
                JSONArray().put(
                    JSONObject().put("fieldPath", "created_at").put("setToServerValue", "REQUEST_TIME")
                )
            )
            .put("currentDocument", JSONObject().put("exists", false))
        val payload = JSONObject().put("writes", JSONArray().put(write)).toString()
        val conn = (URL(url).openConnection() as HttpsURLConnection).apply {
            requestMethod = "POST"
            doOutput = true
            instanceFollowRedirects = false
            connectTimeout = 2000
            readTimeout = 3000
            setRequestProperty("Content-Type", "application/json")
        }
        return try {
            conn.outputStream.use { it.write(payload.toByteArray(Charsets.UTF_8)) }
            val code = conn.responseCode
            code == 200 || code == 409
        } finally {
            conn.disconnect()
        }
    }

    fun sha256Hex(bytes: ByteArray): String {
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
        val out = StringBuilder(64)
        for (b in digest) {
            out.append(String.format("%02x", b))
        }
        return out.toString()
    }
}
