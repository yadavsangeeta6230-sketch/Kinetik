package com.m7wall.android

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RadialGradient
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.SweepGradient
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.view.animation.DecelerateInterpolator
import android.view.animation.LinearInterpolator
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView

// Full-screen obsidian animated overlay shown while switching wallpapers until live-frame confirmation arrives.
class ApplyingOverlayView(context: Context) : FrameLayout(context) {

    enum class Phase {
        APPLYING,
        CONFIRMED,
        FAILED,
        NEEDS_PICKER,
    }

    private val orbView: OrbRingView
    private val titleView: TextView
    private val phaseView: TextView
    private val detailView: TextView
    private val actionsRow: LinearLayout
    private val primaryBtn: Button
    private val closeBtn: Button

    var onRetry: (() -> Unit)? = null
    var onOpenPicker: (() -> Unit)? = null
    var onDismissed: (() -> Unit)? = null

    private var hideRunnable: Runnable? = null

    init {
        visibility = View.GONE
        isClickable = true
        isFocusable = true
        setBackgroundColor(0xEB07080F.toInt())

        val stack = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            setPadding(dp(28), dp(28), dp(28), dp(28))
        }

        orbView = OrbRingView(context)
        stack.addView(orbView, LinearLayout.LayoutParams(dp(168), dp(168)))

        stack.addView(spacer(22))

        titleView = TextView(context).apply {
            textSize = 20f
            setTextColor(0xFFFFFFFF.toInt())
            typeface = Typeface.create("sans-serif-black", Typeface.NORMAL)
            gravity = Gravity.CENTER
            maxLines = 2
        }
        stack.addView(titleView, LinearLayout.LayoutParams(-2, -2))

        stack.addView(spacer(8))

        phaseView = TextView(context).apply {
            textSize = 13.5f
            setTextColor(0xFFC4B5FD.toInt())
            typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            gravity = Gravity.CENTER
            letterSpacing = 0.04f
        }
        stack.addView(phaseView, LinearLayout.LayoutParams(-2, -2))

        stack.addView(spacer(6))

        detailView = TextView(context).apply {
            textSize = 11.5f
            setTextColor(0xFF94A3B8.toInt())
            gravity = Gravity.CENTER
            visibility = View.GONE
        }
        stack.addView(detailView, LinearLayout.LayoutParams(-2, -2))

        stack.addView(spacer(22))

        actionsRow = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
            visibility = View.GONE
        }
        primaryBtn = Button(context).apply {
            isAllCaps = false
            setTextColor(Color.WHITE)
            textSize = 13f
            background = GradientDrawable(
                GradientDrawable.Orientation.TL_BR,
                intArrayOf(0xFF7C3AED.toInt(), 0xFF4C1D95.toInt())
            ).apply { cornerRadius = dp(8).toFloat() }
            setPadding(dp(18), dp(8), dp(18), dp(8))
            setOnClickListener {
                if (orbView.phase == Phase.NEEDS_PICKER) {
                    dismissNow()
                    onOpenPicker?.invoke()
                } else {
                    onRetry?.invoke()
                }
            }
        }
        closeBtn = Button(context).apply {
            text = "Close"
            isAllCaps = false
            setTextColor(0xFFE2E8F0.toInt())
            textSize = 13f
            background = GradientDrawable().apply {
                setColor(0xFF171B2A.toInt())
                cornerRadius = dp(8).toFloat()
                setStroke(dp(1), 0xFF2A2F45.toInt())
            }
            setPadding(dp(18), dp(8), dp(18), dp(8))
            setOnClickListener { dismissNow() }
        }
        actionsRow.addView(primaryBtn, LinearLayout.LayoutParams(-2, -2).apply { marginEnd = dp(10) })
        actionsRow.addView(closeBtn, LinearLayout.LayoutParams(-2, -2))
        stack.addView(actionsRow)

        addView(stack, LayoutParams(-1, -2, Gravity.CENTER))
    }

    fun showApplying(title: String, phase: String = "Preparing live engine…") {
        cancelPendingHide()
        titleView.text = title
        phaseView.text = phase
        phaseView.setTextColor(0xFFC4B5FD.toInt())
        detailView.visibility = View.GONE
        actionsRow.visibility = View.GONE
        orbView.setPhase(Phase.APPLYING)

        if (visibility != View.VISIBLE) {
            alpha = 0f
            scaleX = 1.03f
            scaleY = 1.03f
            visibility = View.VISIBLE
            animate().alpha(1f).scaleX(1f).scaleY(1f)
                .setDuration(190L)
                .setInterpolator(DecelerateInterpolator())
                .start()
        }
    }

    fun updatePhase(phase: String) {
        if (orbView.phase == Phase.APPLYING) {
            phaseView.text = phase
        }
    }

    fun showConfirmed(title: String) {
        cancelPendingHide()
        titleView.text = title
        phaseView.text = "● Live on screen"
        phaseView.setTextColor(0xFF34D399.toInt())
        detailView.visibility = View.GONE
        actionsRow.visibility = View.GONE
        orbView.setPhase(Phase.CONFIRMED)

        val r = Runnable {
            animate().alpha(0f).scaleX(0.97f).scaleY(0.97f)
                .setDuration(280L)
                .withEndAction {
                    visibility = View.GONE
                    orbView.stopAnim()
                    alpha = 1f
                    scaleX = 1f
                    scaleY = 1f
                    onDismissed?.invoke()
                }
                .start()
        }
        hideRunnable = r
        postDelayed(r, 620L)
    }

    fun showFailed(title: String, message: String) {
        cancelPendingHide()
        titleView.text = title
        phaseView.text = "Could not confirm live playback"
        phaseView.setTextColor(0xFFF59E0B.toInt())
        detailView.text = "$message\nLogged for diagnostics."
        detailView.visibility = View.VISIBLE
        primaryBtn.text = "Retry"
        actionsRow.visibility = View.VISIBLE
        orbView.setPhase(Phase.FAILED)
    }

    fun showNeedsPicker(title: String) {
        cancelPendingHide()
        titleView.text = title
        phaseView.text = "Saved as active wallpaper"
        phaseView.setTextColor(0xFF67E8F9.toInt())
        detailView.text = "Tap Set Live Wallpaper to display it on your home screen."
        detailView.visibility = View.VISIBLE
        primaryBtn.text = "Set Live Wallpaper"
        actionsRow.visibility = View.VISIBLE
        orbView.setPhase(Phase.NEEDS_PICKER)
    }

    fun dismissNow() {
        cancelPendingHide()
        animate().cancel()
        visibility = View.GONE
        orbView.stopAnim()
        alpha = 1f
        scaleX = 1f
        scaleY = 1f
        onDismissed?.invoke()
    }

    private fun cancelPendingHide() {
        hideRunnable?.let { removeCallbacks(it) }
        hideRunnable = null
    }

    private fun spacer(heightDp: Int): View = View(context).apply {
        layoutParams = LinearLayout.LayoutParams(1, dp(heightDp))
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()

    // Dual-orbit animated shader rings + stroke-drawn emerald checkmark.
    private class OrbRingView(context: Context) : View(context) {
        var phase: Phase = Phase.APPLYING
            private set

        private var spinDeg = 0f
        private var pulse = 0f
        private var checkProgress = 0f

        private var spinAnim: ValueAnimator? = null
        private var pulseAnim: ValueAnimator? = null
        private var checkAnim: ValueAnimator? = null

        private val outerRect = RectF()
        private val innerRect = RectF()
        private val checkPath = Path()

        private val glowPaint = Paint(Paint.ANTI_ALIAS_FLAG)
        private val trackPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            color = 0x26FFFFFF
        }
        private val outerArcPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            strokeCap = Paint.Cap.ROUND
        }
        private val innerArcPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            strokeCap = Paint.Cap.ROUND
        }
        private val corePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.FILL
        }
        private val checkPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            strokeCap = Paint.Cap.ROUND
            strokeJoin = Paint.Join.ROUND
            color = 0xFF34D399.toInt()
        }

        fun setPhase(next: Phase) {
            phase = next
            when (next) {
                Phase.APPLYING -> {
                    checkProgress = 0f
                    checkAnim?.cancel()
                    startLoops()
                }
                Phase.CONFIRMED -> {
                    stopLoops()
                    checkAnim?.cancel()
                    checkAnim = ValueAnimator.ofFloat(0f, 1f).apply {
                        duration = 320L
                        interpolator = DecelerateInterpolator()
                        addUpdateListener {
                            checkProgress = it.animatedValue as Float
                            invalidate()
                        }
                        start()
                    }
                }
                Phase.FAILED, Phase.NEEDS_PICKER -> {
                    stopLoops()
                    invalidate()
                }
            }
            invalidate()
        }

        fun stopAnim() {
            stopLoops()
            checkAnim?.cancel()
        }

        private fun startLoops() {
            if (spinAnim?.isRunning != true) {
                spinAnim = ValueAnimator.ofFloat(0f, 360f).apply {
                    duration = 1400L
                    repeatCount = ValueAnimator.INFINITE
                    interpolator = LinearInterpolator()
                    addUpdateListener {
                        spinDeg = it.animatedValue as Float
                        invalidate()
                    }
                    start()
                }
            }
            if (pulseAnim?.isRunning != true) {
                pulseAnim = ValueAnimator.ofFloat(0f, 1f).apply {
                    duration = 1100L
                    repeatCount = ValueAnimator.INFINITE
                    repeatMode = ValueAnimator.REVERSE
                    addUpdateListener {
                        pulse = it.animatedValue as Float
                    }
                    start()
                }
            }
        }

        private fun stopLoops() {
            spinAnim?.cancel()
            pulseAnim?.cancel()
        }

        override fun onDetachedFromWindow() {
            stopAnim()
            super.onDetachedFromWindow()
        }

        override fun onDraw(canvas: Canvas) {
            val w = width.toFloat()
            val h = height.toFloat()
            if (w <= 0f || h <= 0f) return
            val cx = w / 2f
            val cy = h / 2f
            val maxR = minOf(cx, cy) * 0.92f
            val stroke = maxR * 0.085f

            val accentHex = when (phase) {
                Phase.APPLYING -> 0xFF7C3AED.toInt()
                Phase.CONFIRMED -> 0xFF34D399.toInt()
                Phase.FAILED -> 0xFFF59E0B.toInt()
                Phase.NEEDS_PICKER -> 0xFF22D3EE.toInt()
            }

            // Ambient radial glow behind the rings.
            val glowAlpha = if (phase == Phase.APPLYING) (0.28f + 0.18f * pulse) else 0.32f
            val glowColor = Color.argb(
                (glowAlpha * 255).toInt(),
                Color.red(accentHex),
                Color.green(accentHex),
                Color.blue(accentHex),
            )
            glowPaint.shader = RadialGradient(
                cx, cy, maxR * 1.15f,
                intArrayOf(glowColor, Color.TRANSPARENT),
                floatArrayOf(0.1f, 1f),
                Shader.TileMode.CLAMP
            )
            canvas.drawCircle(cx, cy, maxR * 1.15f, glowPaint)

            // Soft inner obsidian core disc.
            corePaint.color = 0xFF101322.toInt()
            canvas.drawCircle(cx, cy, maxR * 0.62f, corePaint)

            val outerR = maxR * 0.84f
            val innerR = maxR * 0.66f
            outerRect.set(cx - outerR, cy - outerR, cx + outerR, cy + outerR)
            innerRect.set(cx - innerR, cy - innerR, cx + innerR, cy + innerR)

            trackPaint.strokeWidth = stroke * 0.55f
            canvas.drawOval(outerRect, trackPaint)

            when (phase) {
                Phase.APPLYING -> {
                    outerArcPaint.strokeWidth = stroke
                    outerArcPaint.shader = SweepGradient(
                        cx, cy,
                        intArrayOf(0x007C3AED, 0xFF7C3AED.toInt(), 0xFFD946EF.toInt(), 0xFF22D3EE.toInt()),
                        floatArrayOf(0f, 0.35f, 0.72f, 1f)
                    )
                    canvas.save()
                    canvas.rotate(spinDeg, cx, cy)
                    canvas.drawArc(outerRect, 0f, 250f, false, outerArcPaint)
                    canvas.restore()

                    innerArcPaint.strokeWidth = stroke * 0.65f
                    innerArcPaint.shader = null
                    innerArcPaint.color = 0xBB22D3EE.toInt()
                    canvas.save()
                    canvas.rotate(-spinDeg * 1.35f, cx, cy)
                    canvas.drawArc(innerRect, 20f, 120f, false, innerArcPaint)
                    canvas.restore()

                    // Breathing center dot.
                    corePaint.color = 0xFFE9D5FF.toInt()
                    canvas.drawCircle(cx, cy, maxR * (0.09f + 0.03f * pulse), corePaint)
                }
                Phase.CONFIRMED -> {
                    outerArcPaint.shader = null
                    outerArcPaint.strokeWidth = stroke
                    outerArcPaint.color = 0xFF34D399.toInt()
                    canvas.drawOval(outerRect, outerArcPaint)

                    // Animated checkmark stroke.
                    val p = checkProgress.coerceIn(0f, 1f)
                    val x1 = cx - maxR * 0.25f; val y1 = cy + maxR * 0.02f
                    val x2 = cx - maxR * 0.06f; val y2 = cy + maxR * 0.21f
                    val x3 = cx + maxR * 0.27f; val y3 = cy - maxR * 0.17f
                    checkPath.reset()
                    checkPath.moveTo(x1, y1)
                    if (p <= 0.45f) {
                        val t = p / 0.45f
                        checkPath.lineTo(x1 + (x2 - x1) * t, y1 + (y2 - y1) * t)
                    } else {
                        val t = (p - 0.45f) / 0.55f
                        checkPath.lineTo(x2, y2)
                        checkPath.lineTo(x2 + (x3 - x2) * t, y2 + (y3 - y2) * t)
                    }
                    checkPaint.strokeWidth = stroke * 1.05f
                    canvas.drawPath(checkPath, checkPaint)
                }
                Phase.FAILED, Phase.NEEDS_PICKER -> {
                    outerArcPaint.shader = null
                    outerArcPaint.strokeWidth = stroke
                    outerArcPaint.color = accentHex
                    canvas.drawOval(outerRect, outerArcPaint)

                    checkPaint.color = accentHex
                    checkPaint.strokeWidth = stroke * 0.95f
                    canvas.drawLine(cx, cy - maxR * 0.22f, cx, cy + maxR * 0.06f, checkPaint)
                    corePaint.color = accentHex
                    canvas.drawCircle(cx, cy + maxR * 0.21f, stroke * 0.58f, corePaint)
                    checkPaint.color = 0xFF34D399.toInt()
                }
            }
        }
    }
}
