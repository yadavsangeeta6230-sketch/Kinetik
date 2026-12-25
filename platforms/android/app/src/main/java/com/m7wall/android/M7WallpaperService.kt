package com.m7wall.android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Color
import android.opengl.EGL14
import android.opengl.EGLConfig
import android.opengl.EGLContext
import android.opengl.EGLDisplay
import android.opengl.EGLSurface
import android.os.PowerManager
import android.service.wallpaper.WallpaperService
import android.view.MotionEvent
import android.view.SurfaceHolder
import androidx.core.content.ContextCompat
import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

class M7WallpaperService : WallpaperService() {

    override fun onCreateEngine(): Engine = M7Engine()

    private inner class M7Engine : Engine() {
        private lateinit var store: WallpaperStore
        private var renderThread: RenderThread? = null
        private var receiverRegistered = false

        private val configListener: () -> Unit = {
            renderThread?.reloadConfig()
        }

        private val systemReceiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context?, intent: Intent?) {
                android.util.Log.d("M7Video", "system broadcast: ${intent?.action}")
                renderThread?.wakeNow()
            }
        }

        override fun onCreate(surfaceHolder: SurfaceHolder) {
            super.onCreate(surfaceHolder)
            store = WallpaperStore(applicationContext)
            setTouchEventsEnabled(true)
            store.addListener(configListener)
            val filter = IntentFilter().apply {
                addAction(Intent.ACTION_SCREEN_ON)
                addAction(Intent.ACTION_SCREEN_OFF)
                addAction(Intent.ACTION_USER_PRESENT)
                addAction(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED)
            }
            runCatching {
                ContextCompat.registerReceiver(
                    applicationContext,
                    systemReceiver,
                    filter,
                    // Protected system broadcasts (screen on/off, user present).
                    ContextCompat.RECEIVER_EXPORTED
                )
                receiverRegistered = true
            }.onFailure {
                android.util.Log.e("M7Video", "system receiver registration failed", it)
            }
        }

        override fun onSurfaceCreated(holder: SurfaceHolder) {
            super.onSurfaceCreated(holder)
            stopRenderThread()
            renderThread = RenderThread(applicationContext, store, holder).apply {
                setVisible(isVisible)
                start()
            }
        }

        override fun onSurfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
            super.onSurfaceChanged(holder, format, width, height)
            renderThread?.resize(width, height)
        }

        override fun onVisibilityChanged(visible: Boolean) {
            super.onVisibilityChanged(visible)
            renderThread?.setVisible(visible)
        }

        override fun onTouchEvent(event: MotionEvent) {
            val thread = renderThread ?: return
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN, MotionEvent.ACTION_MOVE -> {
                    thread.setTouch(event.x, event.y, pressed = true, inside = true)
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    thread.setTouch(event.x, event.y, pressed = false, inside = false)
                }
            }
        }

        override fun onSurfaceDestroyed(holder: SurfaceHolder) {
            stopRenderThread()
            super.onSurfaceDestroyed(holder)
        }

        override fun onDestroy() {
            stopRenderThread()
            store.removeListener(configListener)
            store.close()
            if (receiverRegistered) {
                runCatching { applicationContext.unregisterReceiver(systemReceiver) }
                receiverRegistered = false
            }
            super.onDestroy()
        }

        private fun stopRenderThread() {
            renderThread?.requestStop()
            runCatching { renderThread?.join(1500) }
            renderThread = null
        }
    }

    private class RenderThread(
        private val context: Context,
        private val store: WallpaperStore,
        private val holder: SurfaceHolder,
    ) : Thread("m7wall-gl-render") {

        private val lock = ReentrantLock()
        private val wake = lock.newCondition()
        private val powerManager = context.getSystemService(Context.POWER_SERVICE) as PowerManager

        @Volatile private var running = true
        @Volatile private var visible = false
        @Volatile private var configDirty = true
        @Volatile private var surfaceW = 1080
        @Volatile private var surfaceH = 1920
        @Volatile private var touchX = 0.5f
        @Volatile private var touchY = 0.5f
        @Volatile private var touchPressed = 0f
        @Volatile private var touchInside = 0f
        @Volatile private var lastTouchNanos = 0L

        private var eglDisplay: EGLDisplay = EGL14.EGL_NO_DISPLAY
        private var eglContext: EGLContext = EGL14.EGL_NO_CONTEXT
        private var eglSurface: EGLSurface = EGL14.EGL_NO_SURFACE

        fun setVisible(isVisible: Boolean) {
            lock.withLock {
                visible = isVisible
                wake.signalAll()
            }
        }

        fun reloadConfig() {
            lock.withLock {
                configDirty = true
                wake.signalAll()
            }
        }

        fun wakeNow() {
            lock.withLock {
                wake.signalAll()
            }
        }

        fun resize(width: Int, height: Int) {
            surfaceW = width.coerceAtLeast(1)
            surfaceH = height.coerceAtLeast(1)
            wakeNow()
        }

        fun setTouch(x: Float, y: Float, pressed: Boolean, inside: Boolean) {
            touchX = (x / surfaceW.coerceAtLeast(1)).coerceIn(0f, 1f)
            touchY = (1f - y / surfaceH.coerceAtLeast(1)).coerceIn(0f, 1f)
            touchPressed = if (pressed) 1f else 0f
            touchInside = if (inside) 1f else 0f
            lastTouchNanos = System.nanoTime()
        }

        fun requestStop() {
            lock.withLock {
                running = false
                wake.signalAll()
            }
        }

        override fun run() {
            var attempts = 0
            while (running) {
                val retry = runSession()
                if (!retry || !running) break
                attempts++
                if (attempts >= 3) {
                    store.setLastError("Display surface lost repeatedly; reopen the wallpaper")
                    break
                }
                try {
                    sleep(300L * attempts)
                } catch (_: InterruptedException) {
                    break
                }
            }
        }

        // Runs one EGL session. Returns true when the surface was lost and a retry may help.
        private fun runSession(): Boolean {
            if (!initEgl()) {
                store.setLastError("OpenGL ES 3.0 context unavailable on this device")
                return false
            }
            val vertSrc = runCatching {
                context.assets.open("shaders/fullscreen.vert").bufferedReader().use { it.readText() }
            }.getOrNull() ?: run {
                releaseEgl()
                return false
            }
            val fallbackFrag = runCatching {
                context.assets.open("shaders/ronin_storm.frag").bufferedReader().use { it.readText() }
            }.getOrNull()

            val shaderRenderer = GlShaderRenderer(vertSrc).apply {
                initVao()
                if (fallbackFrag != null) compileFragment(fallbackFrag)
            }
            val arena = RoninArena()
            var lastArenaNanos = System.nanoTime()
            val videoRenderer = VideoSurfaceRenderer(context).apply { init() }

            var config = store.load()
            var loadedKey = ""
            var isVideo = false
            var lastVideoError: String? = null
            var slowStreak = 0
            var fastStreak = 0
            var governorCap = 60
            val tintRgb = floatArrayOf(1f, 1f, 1f)
            val silentAudio = floatArrayOf(0f, 0f, 0f, 0f)
            var startNanos = System.nanoTime()
            var surfaceLost = false
            var videoRetryCount = 0
            var videoRetryAt = 0L
            var videoEverDrew = false
            var anyFrameEverDrawn = false
            var confirmedApplyNonce = 0L

            try {
                while (running) {
                    val isVisibleNow = visible
                    val screenOn = powerManager.isInteractive
                    val batteryPaused = config.pauseOnBatterySaver && powerManager.isPowerSaveMode
                    val hasPendingApply = store.getPendingApply() != null

                    // Sleep on condition while hidden or screen-off (0 CPU wakeups),
                    // EXCEPT while fulfilling a user-triggered apply request so the real
                    // live frame confirms onto the wallpaper surface immediately.
                    if ((!isVisibleNow && !hasPendingApply) || !screenOn || (batteryPaused && !hasPendingApply)) {
                        videoRenderer.setPaused(true)
                        lock.withLock {
                            while (running &&
                                ((!visible && store.getPendingApply() == null) ||
                                    !powerManager.isInteractive ||
                                    (config.pauseOnBatterySaver && powerManager.isPowerSaveMode &&
                                        store.getPendingApply() == null))
                            ) {
                                if (configDirty) break
                                // Timed wait: even if a screen-on broadcast is missed,
                                // the loop re-checks visibility every half second.
                                wake.await(500, TimeUnit.MILLISECONDS)
                            }
                        }
                        if (configDirty) {
                            config = store.load()
                            configDirty = false
                        }
                        // Resume smoothly after screen-off / app switch without jarring restart.
                        if (running && visible && powerManager.isInteractive &&
                            !(config.pauseOnBatterySaver && powerManager.isPowerSaveMode)
                        ) {
                            videoRenderer.setPaused(false)
                            videoRenderer.resetFrameWatchdog()
                            videoRenderer.ensurePlaying(System.nanoTime())
                        }
                        continue
                    }

                    if (configDirty) {
                        config = store.load()
                        configDirty = false
                    }

                    val active = config.activeWallpaper()
                    val source = active.playbackSource()
                    val key = "${active.id}:$source:${active.assetName}"
                    val pendingApply = store.getPendingApply()
                    var applyNonceForKey = if (pendingApply != null && pendingApply.first == active.id) {
                        pendingApply.second
                    } else {
                        0L
                    }
                    if (key != loadedKey) {
                        loadedKey = key
                        lastVideoError = null
                        videoRetryCount = 0
                        videoEverDrew = false
                        confirmedApplyNonce = 0L
                        if (active.kind == WallpaperKind.VIDEO && source != null) {
                            isVideo = true
                            videoRenderer.prepare(source, active.rotationDegrees)
                            val err = videoRenderer.lastError
                            store.setLastError(err)
                            if (err != null && applyNonceForKey != 0L) {
                                store.reportApplyFailure(active.id, applyNonceForKey, err)
                            }
                        } else {
                            isVideo = false
                            videoRenderer.stopPlayer()
                            val frag = store.readShaderText(active)
                            if (frag != null && shaderRenderer.compileFragment(frag)) {
                                store.setLastError(null)
                            } else {
                                val err = shaderRenderer.lastError ?: "Shader failed to load"
                                // Keep fallback shader active so a bad import never turns black.
                                store.setLastError(err)
                                if (applyNonceForKey != 0L) {
                                    store.reportApplyFailure(active.id, applyNonceForKey, err)
                                    applyNonceForKey = 0L
                                }
                                if (fallbackFrag != null) {
                                    shaderRenderer.compileFragment(fallbackFrag)
                                }
                            }
                        }
                    }

                    tintRgb[0] = Color.red(config.tintColor) / 255f
                    tintRgb[1] = Color.green(config.tintColor) / 255f
                    tintRgb[2] = Color.blue(config.tintColor) / 255f

                    val frameStart = System.nanoTime()
                    val elapsed = ((frameStart - startNanos) / 1_000_000_000.0).toFloat() * config.shaderSpeed
                    val swapped: Boolean
                    var liveFrameReadyForConfirm = false
                    if (isVideo) {
                        videoRenderer.setPaused(false)
                        videoRenderer.ensurePlaying(frameStart)
                        val vidErr = videoRenderer.lastError
                        if (vidErr != null && vidErr != lastVideoError) {
                            lastVideoError = vidErr
                            store.setLastError(lastVideoError)
                            if (applyNonceForKey != 0L) {
                                store.reportApplyFailure(active.id, applyNonceForKey, vidErr)
                            }
                            videoRetryAt = System.nanoTime() + 1_500_000_000L
                        }
                        if (vidErr != null && videoRetryCount < 3 && System.nanoTime() >= videoRetryAt) {
                            // Rebuild the pipeline up to 3 times with backoff so transient
                            // media server restarts recover without hammering OMX/mediaserver
                            // endlessly on incompatible codecs (e.g. Android 9 1/-22 EINVAL).
                            videoRetryCount++
                            val backoff = minOf(15_000_000_000L, 2_500_000_000L * videoRetryCount)
                            videoRetryAt = System.nanoTime() + backoff
                            lastVideoError = null
                            source?.let { videoRenderer.recover(it, active.rotationDegrees) }
                        } else if (vidErr == null && videoRetryCount < 3 &&
                            videoRenderer.isStalled(frameStart, 4_500_000_000L)
                        ) {
                            // Watchdog: decoder stopped delivering frames silently — recover automatically.
                            videoRetryCount++
                            videoRenderer.resetFrameWatchdog(frameStart)
                            source?.let { videoRenderer.recover(it, active.rotationDegrees) }
                        }
                        val drew = if (vidErr == null) {
                            videoRenderer.draw(surfaceW, surfaceH, config.scalingMode, tintRgb)
                        } else {
                            false
                        }
                        if (drew) {
                            videoEverDrew = true
                            anyFrameEverDrawn = true
                            videoRetryCount = 0
                            swapped = true
                            liveFrameReadyForConfirm = true
                        } else if (!anyFrameEverDrawn) {
                            // Never flash a built-in shader for a user-selected video.
                            // Show clean dark canvas until the first decoded frame arrives.
                            android.opengl.GLES30.glViewport(0, 0, surfaceW.coerceAtLeast(1), surfaceH.coerceAtLeast(1))
                            android.opengl.GLES30.glClearColor(0.043f, 0.051f, 0.078f, 1f)
                            android.opengl.GLES30.glClear(android.opengl.GLES30.GL_COLOR_BUFFER_BIT)
                            anyFrameEverDrawn = true
                            swapped = true
                        } else {
                            // Hold the last good frame while preparing/recovering — zero flicker.
                            swapped = false
                        }
                    } else {
                        val arenaUniforms = if (active.id == "ronin_storm") {
                            val dt = ((frameStart - lastArenaNanos) / 1_000_000_000.0).toFloat()
                            lastArenaNanos = frameStart
                            val aspect = surfaceW.coerceAtLeast(1).toFloat() / surfaceH.coerceAtLeast(1).toFloat()
                            arena.step(dt, aspect, touchX, touchY, touchPressed, touchInside)
                        } else {
                            null
                        }
                        shaderRenderer.draw(
                            surfaceW,
                            surfaceH,
                            elapsed,
                            tintRgb,
                            silentAudio,
                            1f,
                            1f,
                            touchX,
                            touchY,
                            touchPressed,
                            touchInside,
                            arenaUniforms,
                        )
                        anyFrameEverDrawn = true
                        swapped = true
                        liveFrameReadyForConfirm = true
                    }

                    if (swapped) {
                        if (!EGL14.eglSwapBuffers(eglDisplay, eglSurface)) {
                            val err = EGL14.eglGetError()
                            if (err == EGL14.EGL_BAD_SURFACE || err == 0x300E /* EGL_CONTEXT_LOST */) {
                                store.setLastError("Display surface lost; recreating renderer")
                                if (applyNonceForKey != 0L) {
                                    store.reportApplyFailure(active.id, applyNonceForKey, "Display surface lost ($err)")
                                }
                                surfaceLost = true
                                break
                            }
                        } else if (liveFrameReadyForConfirm && applyNonceForKey != 0L &&
                            applyNonceForKey != confirmedApplyNonce
                        ) {
                            // Confirm ONLY after a real frame of the selected wallpaper swapped onto screen.
                            confirmedApplyNonce = applyNonceForKey
                            store.confirmApplyLive(active.id, applyNonceForKey)
                        }
                    }

                    // Auto FPS: 30 idle, 60 briefly after touch.
                    val touchRecent = (System.nanoTime() - lastTouchNanos) < 2_000_000_000L
                    val desiredCap = when (config.fpsMode) {
                        FpsMode.AUTO -> if (touchRecent) 60 else 30
                        FpsMode.THIRTY -> 30
                        FpsMode.SIXTY -> 60
                    }
                    val spentNanos = System.nanoTime() - frameStart
                    val targetHz = desiredCap.coerceAtMost(governorCap)
                    val budgetNanos = 1_000_000_000L / targetHz

                    if (swapped && !isVideo) {
                        if (spentNanos > budgetNanos * 3 / 2) {
                            slowStreak++
                            fastStreak = 0
                            if (slowStreak >= 8 && governorCap > 20) {
                                governorCap = if (governorCap > 30) 30 else 20
                                slowStreak = 0
                            }
                        } else if (spentNanos < budgetNanos / 2) {
                            fastStreak++
                            slowStreak = 0
                            if (fastStreak >= 30 && governorCap < 60) {
                                governorCap = 60
                                fastStreak = 0
                            }
                        }
                    }

                    val sleepMs = (budgetNanos - spentNanos) / 1_000_000L
                    if (sleepMs > 0) {
                        sleep(sleepMs)
                    }
                }
            } finally {
                videoRenderer.release()
                shaderRenderer.release()
                releaseEgl()
            }
            return surfaceLost
        }

        private fun initEgl(): Boolean {
            if (!holder.surface.isValid) return false
            eglDisplay = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
            if (eglDisplay == EGL14.EGL_NO_DISPLAY) return false
            val version = IntArray(2)
            if (!EGL14.eglInitialize(eglDisplay, version, 0, version, 1)) return false

            val configs = arrayOfNulls<EGLConfig>(1)
            val numConfigs = IntArray(1)
            val configAttribs = intArrayOf(
                EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT or 0x0040,
                EGL14.EGL_RED_SIZE, 8,
                EGL14.EGL_GREEN_SIZE, 8,
                EGL14.EGL_BLUE_SIZE, 8,
                EGL14.EGL_ALPHA_SIZE, 8,
                EGL14.EGL_NONE
            )
            val chosePrimary = EGL14.eglChooseConfig(
                eglDisplay, configAttribs, 0, configs, 0, 1, numConfigs, 0
            ) && numConfigs[0] > 0
            if (!chosePrimary) {
                releaseEgl()
                return false
            }

            val ctxAttribs = intArrayOf(EGL14.EGL_CONTEXT_CLIENT_VERSION, 3, EGL14.EGL_NONE)
            eglContext = EGL14.eglCreateContext(eglDisplay, configs[0], EGL14.EGL_NO_CONTEXT, ctxAttribs, 0)
            if (eglContext == EGL14.EGL_NO_CONTEXT) {
                releaseEgl()
                return false
            }

            val surfAttribs = intArrayOf(EGL14.EGL_NONE)
            eglSurface = EGL14.eglCreateWindowSurface(eglDisplay, configs[0], holder.surface, surfAttribs, 0)
            if (eglSurface == EGL14.EGL_NO_SURFACE) {
                releaseEgl()
                return false
            }

            if (!EGL14.eglMakeCurrent(eglDisplay, eglSurface, eglSurface, eglContext)) {
                releaseEgl()
                return false
            }
            store.setGpuVendor(android.opengl.GLES30.glGetString(android.opengl.GLES30.GL_VENDOR))
            return true
        }

        private fun releaseEgl() {
            if (eglDisplay != EGL14.EGL_NO_DISPLAY) {
                EGL14.eglMakeCurrent(
                    eglDisplay, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT
                )
                if (eglSurface != EGL14.EGL_NO_SURFACE) EGL14.eglDestroySurface(eglDisplay, eglSurface)
                if (eglContext != EGL14.EGL_NO_CONTEXT) EGL14.eglDestroyContext(eglDisplay, eglContext)
                EGL14.eglTerminate(eglDisplay)
            }
            eglSurface = EGL14.EGL_NO_SURFACE
            eglContext = EGL14.EGL_NO_CONTEXT
            eglDisplay = EGL14.EGL_NO_DISPLAY
        }
    }
}
