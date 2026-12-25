package com.m7wall.android

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import javax.net.ssl.HttpsURLConnection

// Zero-cost Discover catalog client backed by Firestore metadata and Vercel Blob assets.
// Only invoked lazily from MainActivity when the user opens the Discover tab.
object CatalogClient {

    private const val FIRESTORE_HOST = "firestore.googleapis.com"
    private const val PROJECT_ID = "gen-lang-client-0098076593"
    private const val DATABASE_ID = "ai-studio-m7wall-c805aa1d-496c-4277-bc4b-68d054047366"
    private const val CACHE_TTL_MS = 15L * 60L * 1000L
    private const val MAX_QUERY_BYTES = 2 * 1024 * 1024
    private const val MAX_THUMB_BYTES = 4 * 1024 * 1024
    private const val MAX_ITEM_BYTES = 262_144_000L // 250 MiB, matches firestore.rules

    private val ID_REGEX = Regex("^[a-zA-Z0-9_-]{3,48}$")
    private val SHA_REGEX = Regex("^[a-fA-F0-9]{64}$")

    data class CatalogItem(
        val id: String,
        val title: String,
        val kind: String, // "video" | "shader"
        val platform: String, // "all" | "mobile" | "desktop"
        val resolution: String,
        val sizeBytes: Long,
        val sha256: String,
        val downloadUrl: String,
        val thumbUrl: String,
        val featured: Boolean,
    )

    fun isValidId(id: String): Boolean = ID_REGEX.matches(id)

    fun isValidSha256(sha: String): Boolean = SHA_REGEX.matches(sha)

    private fun isVercelBlobHost(host: String): Boolean {
        val lower = host.lowercase()
        val suffix = ".public.blob.vercel-storage.com"
        if (!lower.endsWith(suffix)) return false
        val sub = lower.removeSuffix(suffix)
        return sub.isNotEmpty() && sub.all { it.isLetterOrDigit() || it == '-' }
    }

    fun isValidDownloadUrl(url: String): Boolean {
        if (url.contains("..") || url.any { it.isWhitespace() }) return false
        val parsed = runCatching { URL(url) }.getOrNull() ?: return false
        if (!parsed.protocol.equals("https", ignoreCase = true) ||
            parsed.userInfo != null ||
            (parsed.port != -1 && parsed.port != 443)
        ) return false
        return isVercelBlobHost(parsed.host) && parsed.path.length > 1
    }

    fun isValidThumbUrl(url: String): Boolean {
        if (url.isEmpty()) return true
        if (url.contains("..") || url.any { it.isWhitespace() }) return false
        val parsed = runCatching { URL(url) }.getOrNull() ?: return false
        if (!parsed.protocol.equals("https", ignoreCase = true)) return false
        if (parsed.userInfo != null) return false
        if (parsed.port != -1 && parsed.port != 443) return false
        return isVercelBlobHost(parsed.host) && parsed.path.length > 1
    }

    private fun isTrustedRedirectHost(url: String): Boolean {
        val parsed = runCatching { URL(url) }.getOrNull() ?: return false
        return parsed.protocol.equals("https", ignoreCase = true) &&
            parsed.userInfo == null &&
            (parsed.port == -1 || parsed.port == 443) &&
            isVercelBlobHost(parsed.host)
    }

    fun safeExtension(item: CatalogItem): String {
        val path = item.downloadUrl.substringBefore('?').substringBefore('#')
        val ext = path.substringAfterLast('.', "").lowercase()
        val allowed = if (item.kind == "shader") {
            setOf("glsl", "frag", "wgsl")
        } else {
            setOf("mp4", "webm", "mkv")
        }
        return if (ext in allowed) ext else if (item.kind == "shader") "glsl" else "mp4"
    }

    fun formatBytes(bytes: Long): String {
        val mb = 1024.0 * 1024.0
        val kb = 1024.0
        return when {
            bytes >= mb -> String.format(java.util.Locale.US, "%.1f MB", bytes / mb)
            bytes >= kb -> String.format(java.util.Locale.US, "%.0f KB", bytes / kb)
            else -> "$bytes B"
        }
    }

    fun parseRunQueryResponse(rawJson: String): List<CatalogItem> {
        val rows = JSONArray(rawJson)
        val out = mutableListOf<CatalogItem>()
        for (i in 0 until rows.length()) {
            val row = rows.optJSONObject(i) ?: continue
            val doc = row.optJSONObject("document") ?: continue
            val name = doc.optString("name", "")
            val id = name.substringAfterLast('/').trim()
            if (!isValidId(id)) continue
            val fields = doc.optJSONObject("fields") ?: continue
            if (!fsBool(fields, "enabled")) continue
            val platform = fsString(fields, "platform").ifBlank { "all" }
            if (platform != "all" && platform != "mobile" && platform != "android") continue
            val kind = fsString(fields, "kind")
            if (kind != "video" && kind != "shader") continue
            val title = fsString(fields, "title").trim().take(80)
            if (title.isEmpty()) continue
            val sizeBytes = fsInt(fields, "size_bytes")
            if (sizeBytes !in 1L..MAX_ITEM_BYTES) continue
            val sha256 = fsString(fields, "sha256").trim().lowercase()
            if (!isValidSha256(sha256)) continue
            val downloadUrl = fsString(fields, "download_url").trim()
            if (!isValidDownloadUrl(downloadUrl)) continue
            val thumbUrl = fsString(fields, "thumb_url").trim()
            if (!isValidThumbUrl(thumbUrl)) continue
            val resolution = fsString(fields, "resolution").trim().ifBlank { "HD" }.take(24)
            out += CatalogItem(
                id = id,
                title = title,
                kind = kind,
                platform = platform,
                resolution = resolution,
                sizeBytes = sizeBytes,
                sha256 = sha256,
                downloadUrl = downloadUrl,
                thumbUrl = thumbUrl,
                featured = fsBool(fields, "featured"),
            )
        }
        return out.sortedWith(
            compareByDescending<CatalogItem> { it.featured }.thenBy { it.title.lowercase() }
        )
    }

    private fun fsString(fields: JSONObject, key: String): String =
        fields.optJSONObject(key)?.optString("stringValue", "") ?: ""

    private fun fsBool(fields: JSONObject, key: String): Boolean =
        fields.optJSONObject(key)?.optBoolean("booleanValue", false) ?: false

    private fun fsInt(fields: JSONObject, key: String): Long {
        val obj = fields.optJSONObject(key) ?: return 0L
        return obj.optString("integerValue", "").toLongOrNull() ?: 0L
    }

    fun fetchCatalog(context: Context, forceRefresh: Boolean = false): List<CatalogItem> {
        val cacheFile = File(context.cacheDir, "catalog-cache.json")
        if (!forceRefresh && cacheFile.isFile) {
            val age = System.currentTimeMillis() - cacheFile.lastModified()
            if (age in 0L until CACHE_TTL_MS) {
                val cached = runCatching { parseRunQueryResponse(cacheFile.readText()) }.getOrNull()
                if (cached != null) return cached
            }
        }

        val url =
            "https://$FIRESTORE_HOST/v1/projects/$PROJECT_ID/databases/$DATABASE_ID/documents:runQuery"
        val queryBody = JSONObject().put(
            "structuredQuery",
            JSONObject()
                .put("from", JSONArray().put(JSONObject().put("collectionId", "catalog")))
                .put(
                    "where",
                    JSONObject().put(
                        "fieldFilter",
                        JSONObject()
                            .put("field", JSONObject().put("fieldPath", "enabled"))
                            .put("op", "EQUAL")
                            .put("value", JSONObject().put("booleanValue", true))
                    )
                )
                .put("limit", 100)
        )

        val conn = (URL(url).openConnection() as HttpsURLConnection).apply {
            requestMethod = "POST"
            instanceFollowRedirects = false
            connectTimeout = 6000
            readTimeout = 10000
            doOutput = true
            setRequestProperty("Content-Type", "application/json")
            setRequestProperty("User-Agent", "M7Wallpaper-Android/${BuildConfig.VERSION_NAME}")
        }
        try {
            conn.outputStream.use { it.write(queryBody.toString().toByteArray(Charsets.UTF_8)) }
            if (conn.responseCode != HttpURLConnection.HTTP_OK) {
                throw IllegalStateException("Catalog request failed (HTTP ${conn.responseCode})")
            }
            val raw = conn.inputStream.use { readLimitedText(it, MAX_QUERY_BYTES) }
            val parsed = parseRunQueryResponse(raw)
            runCatching {
                val tmp = File(context.cacheDir, "catalog-cache.json.tmp")
                tmp.writeText(raw)
                if (cacheFile.exists()) cacheFile.delete()
                tmp.renameTo(cacheFile)
            }
            return parsed
        } finally {
            conn.disconnect()
        }
    }

    fun fetchThumbnail(context: Context, item: CatalogItem): File? {
        if (item.thumbUrl.isEmpty() || !isValidThumbUrl(item.thumbUrl) || !isValidId(item.id)) {
            return null
        }
        val dir = File(context.cacheDir, "catalog-thumbs").apply { mkdirs() }
        val file = File(dir, "${item.id}.img")
        if (file.isFile && file.length() > 128L) return file
        val tmp = File(dir, "${item.id}.img.tmp")
        return runCatching {
            val conn = openSafeGet(item.thumbUrl, initialCheck = ::isValidThumbUrl)
            try {
                if (conn.responseCode != HttpURLConnection.HTTP_OK) return@runCatching null
                val len = conn.contentLengthLong
                if (len > MAX_THUMB_BYTES) return@runCatching null
                conn.inputStream.use { input ->
                    FileOutputStream(tmp).use { output ->
                        val buf = ByteArray(16 * 1024)
                        var total = 0L
                        while (true) {
                            val n = input.read(buf)
                            if (n <= 0) break
                            total += n
                            if (total > MAX_THUMB_BYTES) throw IllegalStateException("Thumb too large")
                            output.write(buf, 0, n)
                        }
                    }
                }
                if (file.exists()) file.delete()
                if (tmp.renameTo(file)) file else null
            } finally {
                conn.disconnect()
            }
        }.onFailure { tmp.delete() }.getOrNull()
    }

    fun downloadVerified(
        item: CatalogItem,
        outFile: File,
        onProgress: (Long, Long) -> Unit,
    ) {
        if (!isValidDownloadUrl(item.downloadUrl)) {
            throw SecurityException("Blocked untrusted catalog download URL")
        }
        if (!isValidSha256(item.sha256) || item.sizeBytes !in 1L..MAX_ITEM_BYTES) {
            throw SecurityException("Invalid catalog integrity metadata")
        }
        val partFile = File(outFile.parentFile, "${outFile.name}.part")
        outFile.parentFile?.mkdirs()
        val conn = openSafeGet(item.downloadUrl, initialCheck = ::isValidDownloadUrl)
        try {
            if (conn.responseCode != HttpURLConnection.HTTP_OK) {
                throw IllegalStateException("Download failed (HTTP ${conn.responseCode})")
            }
            val expectedTotal = if (conn.contentLengthLong > 0L) conn.contentLengthLong else item.sizeBytes
            if (expectedTotal > MAX_ITEM_BYTES) {
                throw IllegalStateException("File exceeds maximum allowed size")
            }
            val digest = MessageDigest.getInstance("SHA-256")
            var total = 0L
            conn.inputStream.use { input ->
                FileOutputStream(partFile).use { output ->
                    val buf = ByteArray(32 * 1024)
                    var lastEmit = 0L
                    while (true) {
                        val n = input.read(buf)
                        if (n <= 0) break
                        total += n
                        if (total > MAX_ITEM_BYTES) {
                            throw IllegalStateException("Download exceeded size cap")
                        }
                        digest.update(buf, 0, n)
                        output.write(buf, 0, n)
                        val now = System.currentTimeMillis()
                        if (now - lastEmit >= 120L || total >= expectedTotal) {
                            lastEmit = now
                            onProgress(total, expectedTotal)
                        }
                    }
                    output.fd.sync()
                }
            }
            val actualSha = digest.digest().joinToString("") { "%02x".format(it) }
            if (!actualSha.equals(item.sha256, ignoreCase = true)) {
                partFile.delete()
                throw SecurityException("Checksum mismatch — download discarded")
            }
            if (outFile.exists()) outFile.delete()
            if (!partFile.renameTo(outFile)) {
                partFile.delete()
                throw IllegalStateException("Could not save downloaded wallpaper")
            }
        } catch (t: Throwable) {
            partFile.delete()
            throw t
        } finally {
            conn.disconnect()
        }
    }

    private fun openSafeGet(
        url: String,
        initialCheck: (String) -> Boolean,
    ): HttpsURLConnection {
        var current = url
        for (hop in 0..5) {
            val allowed = if (hop == 0) initialCheck(current) else isTrustedRedirectHost(current)
            if (!allowed) throw SecurityException("Blocked untrusted redirect host")
            val conn = (URL(current).openConnection() as HttpsURLConnection).apply {
                requestMethod = "GET"
                instanceFollowRedirects = false
                connectTimeout = 8000
                readTimeout = 30000
                setRequestProperty("User-Agent", "M7Wallpaper-Android/${BuildConfig.VERSION_NAME}")
            }
            val code = conn.responseCode
            if (code in 300..399) {
                val loc = conn.getHeaderField("Location")
                conn.disconnect()
                if (loc.isNullOrBlank()) throw IllegalStateException("Redirect missing Location")
                current = loc
                continue
            }
            return conn
        }
        throw IllegalStateException("Too many redirects")
    }

    private fun readLimitedText(stream: java.io.InputStream, maxBytes: Int): String {
        val out = ByteArrayOutputStream()
        val buf = ByteArray(16 * 1024)
        while (true) {
            val n = stream.read(buf)
            if (n <= 0) break
            if (out.size() + n > maxBytes) throw IllegalStateException("Catalog response too large")
            out.write(buf, 0, n)
        }
        return out.toString(Charsets.UTF_8.name())
    }
}
