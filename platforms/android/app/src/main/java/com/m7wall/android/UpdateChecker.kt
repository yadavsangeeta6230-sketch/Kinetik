package com.m7wall.android

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.core.content.FileProvider
import org.json.JSONArray
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import javax.net.ssl.HttpsURLConnection

// GitHub Releases updater scoped strictly to android-v* tags with SHA-256 checks.
object UpdateChecker {

    private const val RELEASES_URL =
        "https://api.github.com/repos/aamir-dev7/M7Wall/releases?per_page=20"
    private const val RELEASE_TAG_PREFIX = "android-v"
    private const val CHECKSUM_NAME = "SHA256SUMS.txt"
    private const val PREFS = "m7wall_updates"
    private const val RETRY_COOLDOWN_MS = 15L * 60L * 1000L
    private const val MAX_API_BYTES = 1024 * 1024
    private const val MAX_SUMS_BYTES = 64 * 1024
    private const val MIN_ASSET_BYTES = 256 * 1024L
    private const val MAX_ASSET_BYTES = 150 * 1024 * 1024L

    private val TRUSTED_HOSTS = setOf(
        "api.github.com",
        "github.com",
        "objects.githubusercontent.com",
        "release-assets.githubusercontent.com",
    )

    data class Version(val major: Int, val minor: Int, val patch: Int) : Comparable<Version> {
        override fun compareTo(other: Version): Int {
            if (major != other.major) return major.compareTo(other.major)
            if (minor != other.minor) return minor.compareTo(other.minor)
            return patch.compareTo(other.patch)
        }
    }

    data class UpdateInfo(
        val version: String,
        val tag: String,
        val releaseUrl: String,
        val assetName: String,
        val assetUrl: String,
        val assetSize: Long,
        val expectedSha256: String,
    )

    sealed class CheckResult {
        data object UpToDate : CheckResult()
        data class Available(val info: UpdateInfo) : CheckResult()
        data class Error(val message: String) : CheckResult()
    }

    sealed class InstallResult {
        data object Launched : InstallResult()
        data object NeedsPermission : InstallResult()
        data class Error(val message: String) : InstallResult()
    }

    fun isTrustedUrl(url: String): Boolean {
        val parsed = runCatching { URL(url) }.getOrNull() ?: return false
        if (!parsed.protocol.equals("https", ignoreCase = true)) return false
        if (parsed.userInfo != null) return false
        if (parsed.port != -1 && parsed.port != 443) return false
        return TRUSTED_HOSTS.any { parsed.host.equals(it, ignoreCase = true) }
    }

    fun parseVersion(raw: String): Version? {
        val trimmed = raw.trim()
        val clean = when {
            trimmed.startsWith(RELEASE_TAG_PREFIX) -> trimmed.removePrefix(RELEASE_TAG_PREFIX)
            trimmed.startsWith("v") || trimmed.startsWith("V") -> trimmed.drop(1)
            else -> trimmed
        }
        if (clean.isEmpty() || clean.contains('-') || clean.contains('+')) return null
        val parts = clean.split('.')
        if (parts.size != 3) return null
        val maj = parts[0].toIntOrNull() ?: return null
        val min = parts[1].toIntOrNull() ?: return null
        val pat = parts[2].toIntOrNull() ?: return null
        if (maj < 0 || min < 0 || pat < 0) return null
        return Version(maj, min, pat)
    }

    fun currentVersionName(context: Context): String {
        val raw = runCatching {
            @Suppress("DEPRECATION")
            context.packageManager.getPackageInfo(context.packageName, 0).versionName
        }.getOrNull().orEmpty()
        return raw.substringBefore('-').ifBlank { "0.1.0" }
    }

    fun parseChecksum(sumsText: String, fileName: String): String? {
        for (line in sumsText.lineSequence()) {
            val parts = line.trim().split(Regex("\\s+"))
            if (parts.size < 2) continue
            val digest = parts[0]
            val name = parts[1].trimStart('*').removePrefix("./")
            if (name == fileName && digest.length == 64 &&
                digest.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' }
            ) {
                return digest.lowercase()
            }
        }
        return null
    }

    fun cleanupOldUpdates(context: Context) {
        val dir = File(context.cacheDir, "updates")
        val files = dir.listFiles() ?: return
        for (f in files) {
            if (f.name.endsWith(".apk") || f.name.endsWith(".part")) {
                runCatching { f.delete() }
            }
        }
    }

    fun recentlyFailed(context: Context, version: String): Boolean {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val lastVer = prefs.getString("last_version", null) ?: return false
        val lastAt = prefs.getLong("attempted_at_ms", 0L)
        return lastVer == version && (System.currentTimeMillis() - lastAt) < RETRY_COOLDOWN_MS
    }

    fun recordAttempt(context: Context, version: String) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit()
            .putString("last_version", version)
            .putLong("attempted_at_ms", System.currentTimeMillis())
            .apply()
    }

    fun checkLatest(context: Context): CheckResult {
        val currentVer = parseVersion(currentVersionName(context))
            ?: return CheckResult.Error("Invalid installed version")
        return try {
            val conn = openTrustedGet(RELEASES_URL, currentVersionName(context))
            val body = try {
                if (conn.responseCode != HttpURLConnection.HTTP_OK) {
                    return CheckResult.Error("GitHub returned HTTP ${conn.responseCode}")
                }
                readBounded(conn, MAX_API_BYTES).toString(Charsets.UTF_8)
            } finally {
                conn.disconnect()
            }

            val arr = JSONArray(body)
            var bestVer: Version? = null
            var bestObj: org.json.JSONObject? = null
            for (i in 0 until arr.length()) {
                val rel = arr.optJSONObject(i) ?: continue
                if (rel.optBoolean("draft", false)) continue
                val tag = rel.optString("tag_name", "")
                if (!tag.startsWith(RELEASE_TAG_PREFIX)) continue
                val ver = parseVersion(tag) ?: continue
                if (ver <= currentVer) continue
                if (bestVer == null || ver > bestVer) {
                    bestVer = ver
                    bestObj = rel
                }
            }
            val rel = bestObj ?: return CheckResult.UpToDate
            val ver = bestVer ?: return CheckResult.UpToDate
            val tag = rel.optString("tag_name", "")
            val htmlUrl = rel.optString("html_url", "")
            val assets = rel.optJSONArray("assets")
                ?: return CheckResult.Error("Release has no downloadable assets")

            var sumsUrl: String? = null
            var signedApk: Triple<String, String, Long>? = null
            var debugApk: Triple<String, String, Long>? = null
            for (i in 0 until assets.length()) {
                val a = assets.optJSONObject(i) ?: continue
                val name = a.optString("name", "")
                val url = a.optString("browser_download_url", "")
                val size = a.optLong("size", 0L)
                when {
                    name == CHECKSUM_NAME -> sumsUrl = url
                    name.endsWith(".apk") && !name.contains("unsigned", ignoreCase = true) -> {
                        if (name.contains("debug", ignoreCase = true)) {
                            debugApk = Triple(name, url, size)
                        } else {
                            signedApk = Triple(name, url, size)
                        }
                    }
                }
            }
            val isDebugBuild = context.packageName.endsWith(".debug")
            val chosen = if (isDebugBuild) {
                signedApk ?: debugApk
            } else {
                signedApk
            } ?: return CheckResult.Error(
                if (isDebugBuild) "Release is missing an installable .apk"
                else "Release has no signed release APK yet"
            )
            val expectedSumsUrl = sumsUrl
                ?: return CheckResult.Error("Release is missing SHA256SUMS.txt")
            val (assetName, assetUrl, assetSize) = chosen

            if (!isTrustedUrl(assetUrl) || !isTrustedUrl(expectedSumsUrl) || !isTrustedUrl(htmlUrl)) {
                return CheckResult.Error("Release URL is not on a trusted GitHub host")
            }
            if (assetSize < MIN_ASSET_BYTES || assetSize > MAX_ASSET_BYTES) {
                return CheckResult.Error("APK size is outside safe bounds")
            }

            val sumsConn = openTrustedGet(expectedSumsUrl, currentVersionName(context))
            val sumsText = try {
                if (sumsConn.responseCode != HttpURLConnection.HTTP_OK) {
                    return CheckResult.Error("Could not download SHA256SUMS.txt")
                }
                readBounded(sumsConn, MAX_SUMS_BYTES).toString(Charsets.UTF_8)
            } finally {
                sumsConn.disconnect()
            }
            val expectedSha = parseChecksum(sumsText, assetName)
                ?: return CheckResult.Error("SHA256SUMS.txt is missing digest for $assetName")

            CheckResult.Available(
                UpdateInfo(
                    version = "${ver.major}.${ver.minor}.${ver.patch}",
                    tag = tag,
                    releaseUrl = htmlUrl,
                    assetName = assetName,
                    assetUrl = assetUrl,
                    assetSize = assetSize,
                    expectedSha256 = expectedSha,
                )
            )
        } catch (e: Exception) {
            CheckResult.Error(e.message?.take(120) ?: "Network error")
        }
    }

    fun checkLatestTag(context: Context, callback: (String?) -> Unit) {
        Thread({
            val tag = (checkLatest(context) as? CheckResult.Available)?.info?.tag
            callback(tag)
        }, "m7wall-update-tag").start()
    }

    fun downloadAndVerify(
        context: Context,
        info: UpdateInfo,
        onProgress: (Long, Long) -> Unit,
    ): File {
        require(isTrustedUrl(info.assetUrl)) { "Untrusted update download URL" }
        val safeName = File(info.assetName).name
        require(safeName.endsWith(".apk")) { "Invalid APK filename" }
        val dir = File(context.cacheDir, "updates").apply { mkdirs() }
        val finalFile = File(dir, safeName)
        val partFile = File(dir, "$safeName.part")

        val conn = openTrustedGet(info.assetUrl, currentVersionName(context))
        try {
            if (conn.responseCode != HttpURLConnection.HTTP_OK) {
                error("Download failed with HTTP ${conn.responseCode}")
            }
            val digest = MessageDigest.getInstance("SHA-256")
            var total = 0L
            var lastReported = 0L
            conn.inputStream.use { input ->
                FileOutputStream(partFile).use { output ->
                    val buf = ByteArray(32 * 1024)
                    while (true) {
                        val n = input.read(buf)
                        if (n <= 0) break
                        total += n
                        if (total > MAX_ASSET_BYTES) {
                            error("Update APK exceeded size limit")
                        }
                        output.write(buf, 0, n)
                        digest.update(buf, 0, n)
                        if (total - lastReported >= 256 * 1024L) {
                            lastReported = total
                            onProgress(total, info.assetSize)
                        }
                    }
                    output.fd.sync()
                }
            }
            onProgress(total, maxOf(info.assetSize, total))
            if (total < MIN_ASSET_BYTES) {
                partFile.delete()
                error("Downloaded APK is too small")
            }
            val actual = digest.digest().joinToString("") { String.format("%02x", it) }
            if (actual != info.expectedSha256) {
                partFile.delete()
                error("SHA-256 verification failed; update discarded")
            }
            if (finalFile.exists()) finalFile.delete()
            check(partFile.renameTo(finalFile)) { "Could not finalize update file" }
            return finalFile
        } catch (e: Exception) {
            partFile.delete()
            throw e
        } finally {
            conn.disconnect()
        }
    }

    fun installApk(context: Context, apkFile: File): InstallResult {
        if (!context.packageManager.canRequestPackageInstalls()) {
            val permIntent = Intent(
                Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                Uri.parse("package:${context.packageName}")
            ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            runCatching { context.startActivity(permIntent) }
            return InstallResult.NeedsPermission
        }
        return try {
            val authority = "${context.packageName}.fileprovider"
            val apkUri = FileProvider.getUriForFile(context, authority, apkFile)
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(apkUri, "application/vnd.android.package-archive")
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            context.startActivity(intent)
            InstallResult.Launched
        } catch (e: Exception) {
            InstallResult.Error(e.message?.take(120) ?: "Could not launch installer")
        }
    }

    fun openReleasePage(context: Context, url: String) {
        if (!isTrustedUrl(url)) return
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url))
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        runCatching { context.startActivity(intent) }
    }

    private fun openTrustedGet(startUrl: String, version: String): HttpsURLConnection {
        var current = startUrl
        repeat(6) {
            check(isTrustedUrl(current)) { "Blocked untrusted update URL" }
            val conn = (URL(current).openConnection() as HttpsURLConnection).apply {
                requestMethod = "GET"
                instanceFollowRedirects = false
                connectTimeout = 5000
                readTimeout = 30000
                if (current.startsWith("https://api.github.com/")) {
                    setRequestProperty("Accept", "application/vnd.github+json")
                }
                setRequestProperty("User-Agent", "M7Wallpaper-Android/$version")
            }
            val code = conn.responseCode
            if (code in 300..399) {
                val loc = conn.getHeaderField("Location")
                conn.disconnect()
                check(!loc.isNullOrBlank()) { "Update redirect missing Location" }
                current = loc
            } else {
                return conn
            }
        }
        error("Too many redirects while checking updates")
    }

    private fun readBounded(conn: HttpURLConnection, maxBytes: Int): ByteArray {
        val out = ByteArrayOutputStream()
        conn.inputStream.use { input ->
            val buf = ByteArray(16 * 1024)
            var total = 0
            while (true) {
                val n = input.read(buf)
                if (n <= 0) break
                total += n
                check(total <= maxBytes) { "Update response exceeded size limit" }
                out.write(buf, 0, n)
            }
        }
        return out.toByteArray()
    }
}
