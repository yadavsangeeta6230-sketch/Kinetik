package com.m7wall.android

import android.graphics.Bitmap
import android.opengl.EGL14
import android.opengl.EGLConfig
import android.opengl.EGLContext
import android.opengl.EGLDisplay
import android.opengl.EGLSurface
import android.opengl.GLES30
import android.util.Log
import java.io.File
import java.io.FileOutputStream
import java.nio.IntBuffer

// Renders one offscreen frame of a shader to a PNG so library cards show a real preview.
object ShaderPreview {

    private const val TAG = "M7Preview"

    fun render(
        vertSource: String,
        fragSource: String,
        outFile: File,
        width: Int = 270,
        height: Int = 480,
    ): Boolean {
        var display: EGLDisplay = EGL14.EGL_NO_DISPLAY
        var context: EGLContext = EGL14.EGL_NO_CONTEXT
        var surface: EGLSurface = EGL14.EGL_NO_SURFACE
        var renderer: GlShaderRenderer? = null
        try {
            display = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
            if (display == EGL14.EGL_NO_DISPLAY) return false
            val version = IntArray(2)
            if (!EGL14.eglInitialize(display, version, 0, version, 1)) return false

            val configs = arrayOfNulls<EGLConfig>(1)
            val num = IntArray(1)
            val configAttribs = intArrayOf(
                EGL14.EGL_RENDERABLE_TYPE, 0x0040, // EGL_OPENGL_ES3_BIT
                EGL14.EGL_SURFACE_TYPE, EGL14.EGL_PBUFFER_BIT,
                EGL14.EGL_RED_SIZE, 8,
                EGL14.EGL_GREEN_SIZE, 8,
                EGL14.EGL_BLUE_SIZE, 8,
                EGL14.EGL_ALPHA_SIZE, 8,
                EGL14.EGL_NONE
            )
            if (!EGL14.eglChooseConfig(display, configAttribs, 0, configs, 0, 1, num, 0) ||
                num[0] == 0
            ) {
                return false
            }
            context = EGL14.eglCreateContext(
                display, configs[0], EGL14.EGL_NO_CONTEXT,
                intArrayOf(EGL14.EGL_CONTEXT_CLIENT_VERSION, 3, EGL14.EGL_NONE), 0
            )
            if (context == EGL14.EGL_NO_CONTEXT) return false
            surface = EGL14.eglCreatePbufferSurface(
                display, configs[0],
                intArrayOf(EGL14.EGL_WIDTH, width, EGL14.EGL_HEIGHT, height, EGL14.EGL_NONE), 0
            )
            if (surface == EGL14.EGL_NO_SURFACE) return false
            if (!EGL14.eglMakeCurrent(display, surface, surface, context)) return false

            renderer = GlShaderRenderer(vertSource).apply { initVao() }
            if (!renderer.compileFragment(fragSource)) {
                Log.w(TAG, "Shader preview compile failed: ${renderer.lastError}")
                return false
            }
            val demoArena = if (fragSource.contains("uHero")) RoninArena.demoUniforms() else null
            renderer.draw(
                width, height, 3.0f,
                floatArrayOf(1f, 1f, 1f),
                floatArrayOf(0.55f, 0.45f, 0.4f, 0.6f),
                1f, 1f, 0.5f, 0.5f, 0f, 0f,
                demoArena,
            )
            GLES30.glFinish()
            val raw = IntBuffer.allocate(width * height)
            GLES30.glReadPixels(0, 0, width, height, GLES30.GL_RGBA, GLES30.GL_UNSIGNED_BYTE, raw)
            val pixels = IntArray(width * height)
            for (y in 0 until height) {
                for (x in 0 until width) {
                    val c = raw.get((height - 1 - y) * width + x)
                    val r = c and 0xFF
                    val g = (c shr 8) and 0xFF
                    val b = (c shr 16) and 0xFF
                    val a = (c shr 24) and 0xFF
                    pixels[y * width + x] = (a shl 24) or (r shl 16) or (g shl 8) or b
                }
            }
            val bitmap = Bitmap.createBitmap(pixels, width, height, Bitmap.Config.ARGB_8888)
            outFile.parentFile?.mkdirs()
            val ok = FileOutputStream(outFile).use {
                bitmap.compress(Bitmap.CompressFormat.PNG, 90, it)
            }
            bitmap.recycle()
            return ok
        } catch (t: Throwable) {
            Log.w(TAG, "Shader preview render failed", t)
            return false
        } finally {
            renderer?.release()
            if (display != EGL14.EGL_NO_DISPLAY) {
                EGL14.eglMakeCurrent(
                    display, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT
                )
                if (surface != EGL14.EGL_NO_SURFACE) EGL14.eglDestroySurface(display, surface)
                if (context != EGL14.EGL_NO_CONTEXT) EGL14.eglDestroyContext(display, context)
                EGL14.eglTerminate(display)
            }
        }
    }
}
