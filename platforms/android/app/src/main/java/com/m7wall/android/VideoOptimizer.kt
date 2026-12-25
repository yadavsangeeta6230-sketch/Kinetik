package com.m7wall.android

import android.app.ActivityManager
import android.content.Context
import android.graphics.SurfaceTexture
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import android.media.MediaMuxer
import android.net.Uri
import android.opengl.EGL14
import android.opengl.EGLConfig
import android.opengl.EGLContext
import android.opengl.EGLDisplay
import android.opengl.EGLExt
import android.opengl.EGLSurface
import android.opengl.GLES11Ext
import android.opengl.GLES20
import android.os.Handler
import android.os.HandlerThread
import android.view.Surface
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.FloatBuffer
import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

// Native hardware MediaCodec video probe & downscaler (zero external deps, keeps APK tiny).
object VideoOptimizer {

    data class VideoMeta(
        val width: Int,
        val height: Int,
        val rotationDegrees: Int,
        val fps: Float,
        val durationMs: Long,
    )

    fun isLowEndDevice(context: Context): Boolean {
        val am = context.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager ?: return false
        if (am.isLowRamDevice) return true
        val memInfo = ActivityManager.MemoryInfo()
        am.getMemoryInfo(memInfo)
        // Treat <= 4.5 GB RAM phones as budget/low-end for video ceiling (720p @ 30 FPS).
        return memInfo.totalMem in 1L..4_831_838_208L
    }

    fun probe(context: Context, uri: Uri): VideoMeta {
        val retriever = MediaMetadataRetriever()
        return try {
            retriever.setDataSource(context, uri)
            val w = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)?.toIntOrNull() ?: 0
            val h = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)?.toIntOrNull() ?: 0
            val rot = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION)?.toIntOrNull() ?: 0
            val dur = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull() ?: 0L
            val fps = probeFps(context, uri)
            VideoMeta(w, h, rot, fps, dur)
        } catch (_: Exception) {
            VideoMeta(0, 0, 0, 0f, 0L)
        } finally {
            runCatching { retriever.release() }
        }
    }

    private fun probeFps(context: Context, uri: Uri): Float {
        val extractor = MediaExtractor()
        return try {
            extractor.setDataSource(context, uri, null)
            for (i in 0 until extractor.trackCount) {
                val fmt = extractor.getTrackFormat(i)
                val mime = fmt.getString(MediaFormat.KEY_MIME).orEmpty()
                if (mime.startsWith("video/")) {
                    return when {
                        fmt.containsKey(MediaFormat.KEY_FRAME_RATE) -> {
                            runCatching { fmt.getInteger(MediaFormat.KEY_FRAME_RATE).toFloat() }
                                .getOrElse {
                                    runCatching { fmt.getFloat(MediaFormat.KEY_FRAME_RATE) }.getOrDefault(30f)
                                }
                        }
                        else -> 30f
                    }
                }
            }
            30f
        } catch (_: Exception) {
            30f
        } finally {
            runCatching { extractor.release() }
        }
    }

    // Transcodes oversized/high-fps videos to a clean H.264 silent MP4 proxy capped at targetW x targetH @ targetFps.
    // Retries once with 16-pixel macroblock alignment for older Qualcomm Android 9 OMX encoders.
    fun optimizeToMp4(
        srcFile: File,
        outFile: File,
        targetW: Int,
        targetH: Int,
        targetFps: Int,
        rotationDegrees: Int,
    ): Boolean {
        if (optimizeToMp4Once(srcFile, outFile, targetW, targetH, targetFps, rotationDegrees)) {
            return true
        }
        val alignedW = (targetW / 16) * 16
        val alignedH = (targetH / 16) * 16
        if (alignedW >= 128 && alignedH >= 128 && (alignedW != targetW || alignedH != targetH)) {
            return optimizeToMp4Once(srcFile, outFile, alignedW, alignedH, targetFps.coerceAtMost(30), rotationDegrees)
        }
        return false
    }

    private fun optimizeToMp4Once(
        srcFile: File,
        outFile: File,
        targetW: Int,
        targetH: Int,
        targetFps: Int,
        rotationDegrees: Int,
    ): Boolean {
        val tmp = File(outFile.parentFile, "${outFile.name}.opt.tmp")
        if (tmp.exists()) tmp.delete()

        val extractor = MediaExtractor()
        var decoder: MediaCodec? = null
        var encoder: MediaCodec? = null
        var muxer: MediaMuxer? = null
        var eglBridge: SurfaceBridge? = null
        var muxerStarted = false
        var trackIndex = -1
        val bufferInfo = MediaCodec.BufferInfo()
        val frameStepUs = 1_000_000L / targetFps.coerceIn(15, 60)

        try {
            extractor.setDataSource(srcFile.absolutePath)
            var videoTrack = -1
            var inputFormat: MediaFormat? = null
            var inputMime = ""
            for (i in 0 until extractor.trackCount) {
                val fmt = extractor.getTrackFormat(i)
                val mime = fmt.getString(MediaFormat.KEY_MIME).orEmpty()
                if (mime.startsWith("video/")) {
                    videoTrack = i
                    inputFormat = fmt
                    inputMime = mime
                    break
                }
            }
            if (videoTrack < 0 || inputFormat == null) return false
            extractor.selectTrack(videoTrack)

            val encFormat = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, targetW, targetH).apply {
                setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
                val pixels = targetW.toLong() * targetH.toLong()
                val bitrate = (pixels * 4L).coerceIn(1_200_000L, 6_000_000L).toInt()
                setInteger(MediaFormat.KEY_BIT_RATE, bitrate)
                setInteger(MediaFormat.KEY_FRAME_RATE, targetFps)
                setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 2)
            }

            encoder = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
            encoder.configure(encFormat, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            val encoderSurface = encoder.createInputSurface()
            encoder.start()

            eglBridge = SurfaceBridge(encoderSurface, targetW, targetH)
            decoder = MediaCodec.createDecoderByType(inputMime)
            decoder.configure(inputFormat, eglBridge.decoderSurface, null, 0)
            decoder.start()

            muxer = MediaMuxer(tmp.absolutePath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
            if (rotationDegrees != 0) {
                runCatching { muxer.setOrientationHint(((rotationDegrees % 360) + 360) % 360) }
            }

            var inputDone = false
            var decodeDone = false
            var encodeDone = false
            var nextOutPtsUs = Long.MIN_VALUE
            var encodedFrames = 0

            while (!encodeDone) {
                if (!inputDone) {
                    val inIdx = decoder.dequeueInputBuffer(10_000L)
                    if (inIdx >= 0) {
                        val inBuf = decoder.getInputBuffer(inIdx)
                        val sampleSize = if (inBuf != null) extractor.readSampleData(inBuf, 0) else -1
                        if (sampleSize < 0) {
                            decoder.queueInputBuffer(inIdx, 0, 0, 0L, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                            inputDone = true
                        } else {
                            val pts = extractor.sampleTime
                            decoder.queueInputBuffer(inIdx, 0, sampleSize, pts, 0)
                            extractor.advance()
                        }
                    }
                }

                // Drain encoder first so output surface never stalls.
                while (true) {
                    val encIdx = encoder.dequeueOutputBuffer(bufferInfo, 0L)
                    when {
                        encIdx == MediaCodec.INFO_TRY_AGAIN_LATER -> break
                        encIdx == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
                            if (muxerStarted) throw IllegalStateException("Encoder format changed twice")
                            trackIndex = muxer.addTrack(encoder.outputFormat)
                            muxer.start()
                            muxerStarted = true
                        }
                        encIdx >= 0 -> {
                            val outBuf = encoder.getOutputBuffer(encIdx)
                            if (outBuf != null && bufferInfo.size > 0 &&
                                (bufferInfo.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) == 0 &&
                                muxerStarted
                            ) {
                                outBuf.position(bufferInfo.offset)
                                outBuf.limit(bufferInfo.offset + bufferInfo.size)
                                muxer.writeSampleData(trackIndex, outBuf, bufferInfo)
                                encodedFrames++
                            }
                            val eos = (bufferInfo.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0
                            encoder.releaseOutputBuffer(encIdx, false)
                            if (eos) {
                                encodeDone = true
                                break
                            }
                        }
                    }
                }

                if (!decodeDone) {
                    val decIdx = decoder.dequeueOutputBuffer(bufferInfo, 10_000L)
                    when {
                        decIdx >= 0 -> {
                            val eos = (bufferInfo.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0
                            val ptsUs = bufferInfo.presentationTimeUs
                            val keep = bufferInfo.size > 0 && (nextOutPtsUs == Long.MIN_VALUE || ptsUs >= nextOutPtsUs)
                            decoder.releaseOutputBuffer(decIdx, keep)
                            if (keep) {
                                eglBridge.awaitAndDraw(ptsUs * 1000L)
                                nextOutPtsUs = if (nextOutPtsUs == Long.MIN_VALUE) ptsUs + frameStepUs else nextOutPtsUs + frameStepUs
                            }
                            if (eos) {
                                decodeDone = true
                                encoder.signalEndOfInputStream()
                            }
                        }
                    }
                }
            }

            if (!muxerStarted || encodedFrames < 2) return false
            runCatching { muxer.stop() }
            muxerStarted = false

            if (!tmp.isFile || tmp.length() <= 16_384L) return false
            if (outFile.exists()) outFile.delete()
            return tmp.renameTo(outFile)
        } catch (_: Exception) {
            return false
        } finally {
            runCatching { decoder?.stop() }
            runCatching { decoder?.release() }
            runCatching { encoder?.stop() }
            runCatching { encoder?.release() }
            runCatching { eglBridge?.release() }
            runCatching { extractor.release() }
            runCatching {
                if (muxerStarted) muxer?.stop()
                muxer?.release()
            }
            if (tmp.exists()) tmp.delete()
        }
    }

    // Minimal EGL14 bridge drawing decoded OES frames onto MediaCodec's input Surface.
    private class SurfaceBridge(encoderSurface: Surface, private val width: Int, private val height: Int) {
        private var eglDisplay: EGLDisplay = EGL14.EGL_NO_DISPLAY
        private var eglContext: EGLContext = EGL14.EGL_NO_CONTEXT
        private var eglSurface: EGLSurface = EGL14.EGL_NO_SURFACE
        private var program = 0
        private var oesTex = 0
        private var aPos = -1
        private var aUv = -1
        private var uMatrix = -1
        private val stMatrix = FloatArray(16)
        private val frameLock = ReentrantLock()
        private val frameCond = frameLock.newCondition()
        private var frameAvailable = false
        private val cbThread = HandlerThread("m7wall-opt-cb").apply { start() }
        private val surfaceTexture: SurfaceTexture
        val decoderSurface: Surface

        private val quadBuf: FloatBuffer = ByteBuffer.allocateDirect(16 * 4)
            .order(ByteOrder.nativeOrder()).asFloatBuffer().apply {
                put(floatArrayOf(
                    -1f, -1f, 0f, 0f,
                    1f, -1f, 1f, 0f,
                    -1f, 1f, 0f, 1f,
                    1f, 1f, 1f, 1f,
                ))
                position(0)
            }

        init {
            eglDisplay = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
            val ver = IntArray(2)
            EGL14.eglInitialize(eglDisplay, ver, 0, ver, 1)
            val attrib = intArrayOf(
                EGL14.EGL_RED_SIZE, 8,
                EGL14.EGL_GREEN_SIZE, 8,
                EGL14.EGL_BLUE_SIZE, 8,
                EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT,
                0x3142, 1, // EGL_RECORDABLE_ANDROID
                EGL14.EGL_NONE
            )
            val configs = arrayOfNulls<EGLConfig>(1)
            val num = IntArray(1)
            if (!EGL14.eglChooseConfig(eglDisplay, attrib, 0, configs, 0, 1, num, 0) || num[0] <= 0) {
                throw IllegalStateException("No recordable EGL config")
            }
            eglContext = EGL14.eglCreateContext(
                eglDisplay, configs[0], EGL14.EGL_NO_CONTEXT,
                intArrayOf(EGL14.EGL_CONTEXT_CLIENT_VERSION, 2, EGL14.EGL_NONE), 0
            )
            eglSurface = EGL14.eglCreateWindowSurface(
                eglDisplay, configs[0], encoderSurface, intArrayOf(EGL14.EGL_NONE), 0
            )
            if (!EGL14.eglMakeCurrent(eglDisplay, eglSurface, eglSurface, eglContext)) {
                throw IllegalStateException("eglMakeCurrent failed")
            }

            val vs = compile(GLES20.GL_VERTEX_SHADER, VERT)
            val fs = compile(GLES20.GL_FRAGMENT_SHADER, FRAG)
            program = GLES20.glCreateProgram()
            GLES20.glAttachShader(program, vs)
            GLES20.glAttachShader(program, fs)
            GLES20.glLinkProgram(program)
            GLES20.glDeleteShader(vs)
            GLES20.glDeleteShader(fs)
            aPos = GLES20.glGetAttribLocation(program, "aPos")
            aUv = GLES20.glGetAttribLocation(program, "aUv")
            uMatrix = GLES20.glGetUniformLocation(program, "uTexMatrix")

            val ids = IntArray(1)
            GLES20.glGenTextures(1, ids, 0)
            oesTex = ids[0]
            GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, oesTex)
            GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES20.GL_TEXTURE_MIN_FILTER, GLES20.GL_LINEAR)
            GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES20.GL_TEXTURE_MAG_FILTER, GLES20.GL_LINEAR)
            GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES20.GL_TEXTURE_WRAP_S, GLES20.GL_CLAMP_TO_EDGE)
            GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES20.GL_TEXTURE_WRAP_T, GLES20.GL_CLAMP_TO_EDGE)

            surfaceTexture = SurfaceTexture(oesTex).apply {
                setOnFrameAvailableListener({
                    frameLock.withLock {
                        frameAvailable = true
                        frameCond.signalAll()
                    }
                }, Handler(cbThread.looper))
            }
            decoderSurface = Surface(surfaceTexture)
        }

        fun awaitAndDraw(ptsNanos: Long) {
            frameLock.withLock {
                if (!frameAvailable) {
                    frameCond.await(250, TimeUnit.MILLISECONDS)
                }
                if (!frameAvailable) return
                frameAvailable = false
            }
            surfaceTexture.updateTexImage()
            surfaceTexture.getTransformMatrix(stMatrix)
            GLES20.glViewport(0, 0, width, height)
            GLES20.glUseProgram(program)
            GLES20.glActiveTexture(GLES20.GL_TEXTURE0)
            GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, oesTex)
            GLES20.glUniformMatrix4fv(uMatrix, 1, false, stMatrix, 0)
            quadBuf.position(0)
            GLES20.glEnableVertexAttribArray(aPos)
            GLES20.glVertexAttribPointer(aPos, 2, GLES20.GL_FLOAT, false, 16, quadBuf)
            quadBuf.position(2)
            GLES20.glEnableVertexAttribArray(aUv)
            GLES20.glVertexAttribPointer(aUv, 2, GLES20.GL_FLOAT, false, 16, quadBuf)
            GLES20.glDrawArrays(GLES20.GL_TRIANGLE_STRIP, 0, 4)
            EGLExt.eglPresentationTimeANDROID(eglDisplay, eglSurface, ptsNanos)
            EGL14.eglSwapBuffers(eglDisplay, eglSurface)
        }

        fun release() {
            runCatching { decoderSurface.release() }
            runCatching { surfaceTexture.release() }
            runCatching { cbThread.quitSafely() }
            if (program != 0) GLES20.glDeleteProgram(program)
            if (oesTex != 0) GLES20.glDeleteTextures(1, intArrayOf(oesTex), 0)
            if (eglDisplay != EGL14.EGL_NO_DISPLAY) {
                EGL14.eglMakeCurrent(eglDisplay, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT)
                if (eglSurface != EGL14.EGL_NO_SURFACE) EGL14.eglDestroySurface(eglDisplay, eglSurface)
                if (eglContext != EGL14.EGL_NO_CONTEXT) EGL14.eglDestroyContext(eglDisplay, eglContext)
                EGL14.eglTerminate(eglDisplay)
            }
        }

        private fun compile(type: Int, src: String): Int {
            val s = GLES20.glCreateShader(type)
            GLES20.glShaderSource(s, src)
            GLES20.glCompileShader(s)
            return s
        }

        companion object {
            private const val VERT = """
attribute vec4 aPos;
attribute vec4 aUv;
uniform mat4 uTexMatrix;
varying vec2 vUv;
void main() {
    gl_Position = aPos;
    vUv = (uTexMatrix * aUv).xy;
}
"""
            private const val FRAG = """
#extension GL_OES_EGL_image_external : require
precision mediump float;
varying vec2 vUv;
uniform samplerExternalOES sTex;
void main() {
    gl_FragColor = texture2D(sTex, vUv);
}
"""
        }
    }
}
