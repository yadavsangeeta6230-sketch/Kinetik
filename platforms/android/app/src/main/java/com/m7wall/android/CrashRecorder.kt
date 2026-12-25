package com.m7wall.android

import android.content.Context
import org.json.JSONObject
import java.io.File

// Writes the last uncaught crash locally. DiagnosticsClient uploads it later only
// when the user has opted in; the file always survives the crash for support.
object CrashRecorder {

    private const val FILE_NAME = "crash-pending.json"
    private const val MAX_MESSAGE = 400

    fun record(context: Context, throwable: Throwable) {
        runCatching {
            val detail = buildString {
                append(throwable.javaClass.name)
                append(": ")
                append(throwable.message ?: "no message")
                throwable.stackTrace.firstOrNull()?.let {
                    append(" at ")
                    append(it)
                }
            }
            val payload = JSONObject()
                .put("severity", "PANIC")
                .put("message", WallpaperStore.redactUserText(detail).take(MAX_MESSAGE))
                .put("createdDay", System.currentTimeMillis() / 86_400_000L)
            File(context.filesDir, FILE_NAME).writeText(payload.toString())
        }
    }

    fun recordPayload(context: Context, payload: JSONObject) {
        runCatching {
            File(context.filesDir, FILE_NAME).writeText(payload.toString())
        }
    }

    fun read(context: Context): JSONObject? = runCatching {
        val file = File(context.filesDir, FILE_NAME)
        if (!file.isFile) null else JSONObject(file.readText())
    }.getOrNull()

    fun clear(context: Context) {
        runCatching { File(context.filesDir, FILE_NAME).delete() }
    }
}
