package com.m7wall.android

import android.app.WallpaperManager
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.res.ColorStateList
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Bundle
import android.provider.OpenableColumns
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.animation.AccelerateInterpolator
import android.view.animation.DecelerateInterpolator
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.SeekBar
import android.widget.Switch
import android.widget.TextView
import android.widget.Toast
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AlertDialog
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import java.io.File
import java.util.UUID
import java.util.concurrent.Executors

class MainActivity : AppCompatActivity() {

    private lateinit var store: WallpaperStore
    private lateinit var config: AppConfig

    private lateinit var rootFrame: FrameLayout
    private lateinit var libraryContainer: LinearLayout
    private lateinit var librarySection: LinearLayout
    private lateinit var discoverSection: LinearLayout
    private lateinit var discoverContainer: LinearLayout
    private lateinit var discoverStatusLabel: TextView
    private lateinit var tabLibraryBtn: TextView
    private lateinit var tabDiscoverBtn: TextView
    private lateinit var statusLabel: TextView
    private lateinit var errorBanner: TextView
    private lateinit var scalingChips: LinearLayout
    private lateinit var fpsChips: LinearLayout

    private var settingsOverlay: FrameLayout? = null
    private var settingsSheet: LinearLayout? = null
    private var settingsContent: LinearLayout? = null
    private var settingsOpen = false

    private var updateBanner: LinearLayout? = null
    private var applyingOverlay: ApplyingOverlayView? = null
    private var activeApplyItem: WallpaperItem? = null
    private var activeApplyNonce: Long = 0L
    private var activeApplyStartMs: Long = 0L
    private val uiHandler = android.os.Handler(android.os.Looper.getMainLooper())
    private var applyPollRunnable: Runnable? = null
    private var favButton: FrameLayout? = null
    private var favIcon: ImageView? = null
    private var updateStatusLabel: TextView? = null
    private var updateText: TextView? = null
    private var updateActionBtn: Button? = null
    private var updateOpenBtn: Button? = null
    private var checkUpdatesBtn: Button? = null
    private var updateMessage: String? = null
    private var updateStatusMessage: String? = null
    private var updateStatusColorRes: Int = R.color.m7_muted

    private var favoritesOnly = false
    private var showingDiscover = false
    private var catalogLoadedOnce = false
    private var catalogLoading = false
    private var catalogError: String? = null
    private var catalogItems: List<CatalogClient.CatalogItem> = emptyList()
    private val catalogProgress = LinkedHashMap<String, Int>()
    private val catalogFailed = LinkedHashMap<String, String>()
    private var updateBusy = false
    private var pendingUpdate: UpdateChecker.UpdateInfo? = null
    private var downloadedApk: File? = null

    private val cardViews = LinkedHashMap<String, FrameLayout>()
    private val activeBorders = LinkedHashMap<String, View>()
    private val activeBadges = LinkedHashMap<String, TextView>()
    private val thumbExecutor = Executors.newFixedThreadPool(2)

    private val pickVideosLauncher =
        registerForActivityResult(ActivityResultContracts.GetMultipleContents()) { uris ->
            if (!uris.isNullOrEmpty()) importUris(uris, WallpaperKind.VIDEO)
        }

    private val pickShadersLauncher =
        registerForActivityResult(ActivityResultContracts.GetMultipleContents()) { uris ->
            if (!uris.isNullOrEmpty()) importUris(uris, WallpaperKind.SHADER)
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        store = WallpaperStore(this)
        config = store.load()

        rootFrame = FrameLayout(this).apply { setBackgroundColor(getColor(R.color.m7_bg)) }
        val scroll = ScrollView(this).apply {
            setBackgroundColor(Color.TRANSPARENT)
            isFillViewport = true
        }
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(18), dp(18), dp(18), dp(28))
        }
        // targetSdk 35 draws edge-to-edge: keep content clear of the status/nav bars.
        ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
            val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars())
            view.setPadding(dp(18), dp(18) + bars.top, dp(18), dp(28) + bars.bottom)
            insets
        }
        scroll.addView(root)
        rootFrame.addView(scroll, FrameLayout.LayoutParams(-1, -1))
        buildContent(root)
        val overlay = ApplyingOverlayView(this).apply {
            onOpenPicker = { openLiveWallpaperPicker() }
            onRetry = { activeApplyItem?.let { beginApplyWithOverlay(it) } }
            onDismissed = { stopApplyPolling() }
        }
        applyingOverlay = overlay
        rootFrame.addView(overlay, FrameLayout.LayoutParams(-1, -1))
        setContentView(rootFrame)

        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (settingsOpen) {
                    closeSettings()
                } else {
                    isEnabled = false
                    onBackPressedDispatcher.onBackPressed()
                }
            }
        })

        refreshErrorBanner()
        renderLibrary()
        UpdateChecker.cleanupOldUpdates(this)
        DiagnosticsClient.syncHeartbeatIfEnabled(this, config)
        DiagnosticsClient.syncPendingCrashIfEnabled(this, config)
        if (config.autoUpdate) runUpdateCheck(manual = false)
    }

    override fun onResume() {
        super.onResume()
        refreshErrorBanner()
    }

    override fun onDestroy() {
        stopApplyPolling()
        store.close()
        thumbExecutor.shutdownNow()
        super.onDestroy()
    }

    // ---------------------------------------------------------------- content

    private fun buildContent(root: LinearLayout) {
        root.addView(buildHeader())
        root.addView(spacer(14))

        root.addView(
            primaryButton("Set as Live Wallpaper") {
                val intent = Intent(WallpaperManager.ACTION_CHANGE_LIVE_WALLPAPER).apply {
                    putExtra(
                        WallpaperManager.EXTRA_LIVE_WALLPAPER_COMPONENT,
                        ComponentName(this@MainActivity, M7WallpaperService::class.java)
                    )
                }
                runCatching { startActivity(intent) }
                    .onFailure { toast("Your launcher does not support the live wallpaper picker.") }
            },
            LinearLayout.LayoutParams(-1, -2)
        )
        root.addView(spacer(8))

        statusLabel = text("Ready · tap a wallpaper to apply", 11f, R.color.m7_ok)
        root.addView(statusLabel)
        errorBanner = text("", 11f, R.color.m7_warn).apply {
            visibility = View.GONE
            setPadding(0, dp(3), 0, 0)
        }
        root.addView(errorBanner)
        root.addView(spacer(12))

        // Compact Library | Discover segmented switcher
        val switcher = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            background = roundedBg(getColor(R.color.m7_surface), dp(8))
            setPadding(dp(3), dp(3), dp(3), dp(3))
        }
        tabLibraryBtn = segmentTab("Library", selected = true) { switchMainTab(discover = false) }
        tabDiscoverBtn = segmentTab("Discover", selected = false) { switchMainTab(discover = true) }
        switcher.addView(tabLibraryBtn, LinearLayout.LayoutParams(0, -2, 1f).apply { marginEnd = dp(3) })
        switcher.addView(tabDiscoverBtn, LinearLayout.LayoutParams(0, -2, 1f))
        root.addView(switcher, LinearLayout.LayoutParams(-1, -2))
        root.addView(spacer(12))

        // Library section
        librarySection = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        // Library header: title + favorites (★) + add (+) grouped on the left.
        val libHeader = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        libHeader.addView(text("Library", 17f, R.color.m7_text, bold = true, font = FONT_DISPLAY),
            LinearLayout.LayoutParams(-2, -2).apply { marginEnd = dp(10) })
        val starBtn = iconButton(R.drawable.ic_m7_star) {
            favoritesOnly = !favoritesOnly
            updateFavoritesButtonUi()
            renderLibrary()
        }.apply {
            contentDescription = "Filter favorites"
        }
        favButton = starBtn
        favIcon = starBtn.getChildAt(0) as? ImageView
        libHeader.addView(starBtn, LinearLayout.LayoutParams(dp(34), dp(34)).apply { marginEnd = dp(6) })
        libHeader.addView(iconButton(R.drawable.ic_m7_add) {
            pickVideosLauncher.launch("video/*")
        }.apply {
            contentDescription = "Add video wallpaper"
        }, LinearLayout.LayoutParams(dp(34), dp(34)))
        libHeader.addView(View(this), LinearLayout.LayoutParams(0, 1, 1f))
        updateFavoritesButtonUi()
        librarySection.addView(libHeader)
        librarySection.addView(spacer(8))

        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = roundedBg(getColor(R.color.m7_card), dp(7))
            setPadding(dp(10), dp(10), dp(10), dp(10))
        }
        libraryContainer = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        box.addView(libraryContainer)
        librarySection.addView(box)
        root.addView(librarySection)

        // Discover section (lazy-loaded only when opened)
        discoverSection = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            visibility = View.GONE
        }
        val discHeader = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        discHeader.addView(
            text("Discover", 17f, R.color.m7_text, bold = true, font = FONT_DISPLAY),
            LinearLayout.LayoutParams(0, -2, 1f)
        )
        discHeader.addView(secondaryButton("Refresh") { loadCatalog(forceRefresh = true) })
        discoverSection.addView(discHeader)
        discoverStatusLabel = text("Online packs verified with SHA-256", 11f, R.color.m7_muted).apply {
            setPadding(0, dp(3), 0, dp(6))
        }
        discoverSection.addView(discoverStatusLabel)
        val discBox = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = roundedBg(getColor(R.color.m7_card), dp(7))
            setPadding(dp(10), dp(10), dp(10), dp(10))
        }
        discoverContainer = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        discBox.addView(discoverContainer)
        discoverSection.addView(discBox)
        root.addView(discoverSection)
        root.addView(spacer(12))

        root.addView(buildPlaybackCard())
        root.addView(spacer(16))
        root.addView(
            text("M7Wallpaper · Android preview", 10f, R.color.m7_muted).apply {
                gravity = Gravity.CENTER_HORIZONTAL
            },
            LinearLayout.LayoutParams(-1, -2)
        )
    }

    private fun buildHeader(): LinearLayout {
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        row.addView(ImageView(this).apply {
            setImageResource(R.drawable.ic_brand_logo)
            scaleType = ImageView.ScaleType.FIT_CENTER
        }, LinearLayout.LayoutParams(dp(40), dp(40)))

        val titleCol = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(10), 0, 0, 0)
        }
        titleCol.addView(TextView(this).apply {
            text = "M7Wall"
            setTextColor(getColor(R.color.m7_text))
            textSize = 23f
            typeface = Typeface.create(FONT_DISPLAY, Typeface.NORMAL)
            letterSpacing = 0.01f
        })
        titleCol.addView(TextView(this).apply {
            text = "LIVE WALLPAPER STUDIO"
            setTextColor(getColor(R.color.m7_muted))
            textSize = 8f
            letterSpacing = 0.22f
            typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        })
        row.addView(titleCol, LinearLayout.LayoutParams(0, -2, 1f))
        row.addView(iconButton(R.drawable.ic_m7_settings) { openSettings() },
            LinearLayout.LayoutParams(dp(38), dp(38)))
        return row
    }

    private fun buildPlaybackCard(): LinearLayout {
        val card = cardContainer()
        card.addView(cardTitle("Playback"))
        card.addView(sectionTitle("Video scaling"))
        scalingChips = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        card.addView(scalingChips)
        renderScalingChips()
        card.addView(spacer(8))
        card.addView(sectionTitle("Frame rate"))
        fpsChips = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        card.addView(fpsChips)
        renderFpsChips()
        card.addView(spacer(4))
        card.addView(text("Wallpapers play silently (audio disabled).", 11f, R.color.m7_muted))
        return card
    }

    private fun renderScalingChips() {
        scalingChips.removeAllViews()
        ScalingMode.entries.forEach { mode ->
            scalingChips.addView(
                chip(mode.label, config.scalingMode == mode) {
                    config = config.copy(scalingMode = mode)
                    store.save(config)
                    renderScalingChips()
                },
                LinearLayout.LayoutParams(-2, -2).apply { marginEnd = dp(6) }
            )
        }
    }

    private fun renderFpsChips() {
        fpsChips.removeAllViews()
        FpsMode.entries.forEach { mode ->
            fpsChips.addView(
                chip(mode.label, config.fpsMode == mode) {
                    config = config.copy(fpsMode = mode)
                    store.save(config)
                    renderFpsChips()
                },
                LinearLayout.LayoutParams(-2, -2).apply { marginEnd = dp(6) }
            )
        }
    }

    // ---------------------------------------------------------------- discover

    private fun segmentTab(label: String, selected: Boolean, onClick: () -> Unit): TextView =
        TextView(this).apply {
            text = label
            textSize = 12.5f
            gravity = Gravity.CENTER
            setTextColor(if (selected) Color.WHITE else getColor(R.color.m7_muted))
            background = if (selected) roundedBg(getColor(R.color.m7_accent), dp(6)) else null
            setTypeface(null, if (selected) Typeface.BOLD else Typeface.NORMAL)
            setPadding(dp(10), dp(8), dp(10), dp(8))
            isClickable = true
            isFocusable = true
            setOnClickListener { onClick() }
        }

    private fun styleSegmentTab(view: TextView, selected: Boolean) {
        view.setTextColor(if (selected) Color.WHITE else getColor(R.color.m7_muted))
        view.background = if (selected) roundedBg(getColor(R.color.m7_accent), dp(6)) else null
        view.setTypeface(null, if (selected) Typeface.BOLD else Typeface.NORMAL)
    }

    private fun switchMainTab(discover: Boolean) {
        showingDiscover = discover
        styleSegmentTab(tabLibraryBtn, !discover)
        styleSegmentTab(tabDiscoverBtn, discover)
        librarySection.visibility = if (discover) View.GONE else View.VISIBLE
        discoverSection.visibility = if (discover) View.VISIBLE else View.GONE
        if (discover && !catalogLoadedOnce && !catalogLoading) {
            loadCatalog(forceRefresh = false)
        } else if (discover) {
            renderDiscover()
        }
    }

    private fun loadCatalog(forceRefresh: Boolean) {
        if (catalogLoading) return
        catalogLoading = true
        catalogError = null
        discoverStatusLabel.text = "Loading online catalog…"
        renderDiscover()
        Thread({
            val result = runCatching { CatalogClient.fetchCatalog(applicationContext, forceRefresh) }
            runOnUiThread {
                if (isFinishing || isDestroyed) return@runOnUiThread
                catalogLoading = false
                catalogLoadedOnce = true
                result.onSuccess { items ->
                    catalogItems = items
                    catalogError = null
                    discoverStatusLabel.text = if (items.isEmpty()) {
                        "No packs published yet · check back soon"
                    } else {
                        "${items.size} verified wallpaper(s) available"
                    }
                }.onFailure { err ->
                    catalogError = err.message ?: "Could not load catalog"
                    discoverStatusLabel.text = "Offline or catalog unavailable"
                }
                renderDiscover()
            }
        }, "m7wall-catalog-fetch").start()
    }

    private fun findLibraryItemForCatalog(item: CatalogClient.CatalogItem): WallpaperItem? =
        config.library.firstOrNull {
            it.id == "cat_${item.id}" || it.title.equals(item.title, ignoreCase = true)
        }

    private fun renderDiscover() {
        if (!::discoverContainer.isInitialized) return
        discoverContainer.removeAllViews()
        if (catalogLoading && catalogItems.isEmpty()) {
            discoverContainer.addView(text("Fetching wallpaper catalog…", 12f, R.color.m7_muted))
            return
        }
        val err = catalogError
        if (err != null && catalogItems.isEmpty()) {
            discoverContainer.addView(text("Could not load catalog: $err", 12f, R.color.m7_warn))
            discoverContainer.addView(spacer(6))
            discoverContainer.addView(secondaryButton("Retry") { loadCatalog(forceRefresh = true) })
            return
        }
        if (catalogItems.isEmpty()) {
            discoverContainer.addView(
                text("No online wallpapers published yet. Add items in Admin → Catalog.", 12f, R.color.m7_muted)
            )
            return
        }
        val screenW = resources.displayMetrics.widthPixels
        val gap = dp(8)
        val cardW = (screenW - dp(18) * 2 - dp(10) * 2 - gap) / 2
        val previewH = cardW * 10 / 9
        for (chunk in catalogItems.chunked(2)) {
            val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            chunk.forEachIndexed { index, item ->
                val card = buildCatalogCard(item, previewH)
                val lp = LinearLayout.LayoutParams(cardW, -2)
                if (index == 0 && chunk.size > 1) lp.marginEnd = gap
                row.addView(card, lp)
            }
            if (chunk.size == 1) row.addView(View(this), LinearLayout.LayoutParams(cardW, 1))
            discoverContainer.addView(row)
            discoverContainer.addView(spacer(8))
        }
    }

    private fun buildCatalogCard(item: CatalogClient.CatalogItem, previewH: Int): LinearLayout {
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = roundedBg(getColor(R.color.m7_surface), dp(7))
            clipToOutline = true
        }
        val preview = FrameLayout(this).apply {
            background = GradientDrawable(
                GradientDrawable.Orientation.TL_BR,
                if (item.kind == "shader") intArrayOf(0xFF1A0C3A.toInt(), 0xFF6366F1.toInt())
                else intArrayOf(0xFF101630.toInt(), 0xFF38BDF8.toInt())
            )
        }
        val img = ImageView(this).apply { scaleType = ImageView.ScaleType.CENTER_CROP }
        preview.addView(img, FrameLayout.LayoutParams(-1, -1))
        if (item.thumbUrl.isNotEmpty()) {
            val key = "cat_thumb:${item.id}"
            img.tag = key
            thumbExecutor.execute {
                val file = CatalogClient.fetchThumbnail(applicationContext, item) ?: return@execute
                val bmp = runCatching { BitmapFactory.decodeFile(file.absolutePath) }.getOrNull() ?: return@execute
                runOnUiThread {
                    if (isFinishing || isDestroyed) return@runOnUiThread
                    if (img.tag == key) img.setImageBitmap(bmp)
                }
            }
        }
        preview.addView(TextView(this).apply {
            text = item.kind.uppercase()
            textSize = 7f
            letterSpacing = 0.08f
            setTextColor(Color.WHITE)
            setPadding(dp(5), dp(2), dp(5), dp(2))
            background = roundedBg(0xAA000000.toInt(), dp(4))
        }, FrameLayout.LayoutParams(-2, -2, Gravity.TOP or Gravity.START).apply {
            setMargins(dp(6), dp(6), 0, 0)
        })
        card.addView(preview, LinearLayout.LayoutParams(-1, previewH))

        val body = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(8), dp(7), dp(8), dp(8))
        }
        body.addView(text(item.title, 11.5f, R.color.m7_text, bold = true).apply {
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        })
        body.addView(
            text("${item.resolution} · ${CatalogClient.formatBytes(item.sizeBytes)}", 9.5f, R.color.m7_muted)
                .apply { setPadding(0, dp(2), 0, dp(6)) }
        )

        val installed = findLibraryItemForCatalog(item)
        val pct = catalogProgress[item.id]
        val failMsg = catalogFailed[item.id]
        val actionBtn: View = when {
            pct != null -> secondaryButton("$pct%") {}.apply { isEnabled = false }
            installed != null -> primaryButton("Apply") {
                beginApplyWithOverlay(installed)
            }
            else -> primaryButton("Download") { startCatalogDownload(item) }
        }
        body.addView(actionBtn, LinearLayout.LayoutParams(-1, -2))
        if (failMsg != null) {
            body.addView(text(failMsg, 9f, R.color.m7_warn).apply {
                maxLines = 2
                setPadding(0, dp(3), 0, 0)
            })
        }
        card.addView(body)
        return card
    }

    private fun startCatalogDownload(item: CatalogClient.CatalogItem) {
        if (catalogProgress.containsKey(item.id)) return
        catalogFailed.remove(item.id)
        catalogProgress[item.id] = 0
        renderDiscover()
        Thread({
            val wpId = "cat_${item.id}"
            val ext = CatalogClient.safeExtension(item)
            val wpDir = File(filesDir, "wallpapers").apply { mkdirs() }
            val outFile = File(wpDir, "$wpId.$ext")
            val result = runCatching {
                CatalogClient.downloadVerified(item, outFile) { done, total ->
                    val pct = if (total > 0L) ((done * 100L) / total).toInt().coerceIn(0, 100) else 0
                    runOnUiThread {
                        if (isFinishing || isDestroyed) return@runOnUiThread
                        if (catalogProgress[item.id] != pct) {
                            catalogProgress[item.id] = pct
                            if (showingDiscover) renderDiscover()
                        }
                    }
                }
                val kind = if (item.kind == "shader") WallpaperKind.SHADER else WallpaperKind.VIDEO
                var rotationDegrees = 0
                if (kind == WallpaperKind.VIDEO) {
                    val isLowEnd = VideoOptimizer.isLowEndDevice(applicationContext)
                    val dm = resources.displayMetrics
                    val maxLongSide = WallpaperStore.resolveTargetMaxLongSide(dm.widthPixels, dm.heightPixels, isLowEnd)
                    val meta = VideoOptimizer.probe(applicationContext, Uri.fromFile(outFile))
                    rotationDegrees = meta.rotationDegrees
                    if (WallpaperStore.shouldOptimizeVideo(meta.width, meta.height, maxLongSide, isLowEnd, meta.fps)) {
                        val (capW, capH) = WallpaperStore.computeVideoCapDimensions(meta.width, meta.height, maxLongSide)
                        val optimized = VideoOptimizer.optimizeToMp4(
                            srcFile = outFile,
                            outFile = outFile,
                            targetW = capW,
                            targetH = capH,
                            targetFps = if (isLowEnd) 30 else 60,
                            rotationDegrees = meta.rotationDegrees,
                        )
                        if (!optimized && maxOf(meta.width, meta.height) > 2160) {
                            outFile.delete()
                            throw IllegalStateException("4K video too heavy for this device")
                        }
                    }
                }
                val thumbPath = if (kind == WallpaperKind.VIDEO) {
                    store.generateVideoThumbnail(wpId, outFile.absolutePath)
                } else null
                WallpaperItem(
                    id = wpId,
                    title = item.title,
                    kind = kind,
                    uri = null,
                    localPath = outFile.absolutePath,
                    thumbPath = thumbPath,
                    rotationDegrees = rotationDegrees,
                )
            }
            runOnUiThread {
                if (isFinishing || isDestroyed) return@runOnUiThread
                catalogProgress.remove(item.id)
                result.onSuccess { wp ->
                    config = config.copy(
                        library = config.library.filterNot { it.id == wp.id } + wp
                    )
                    store.save(config)
                    renderLibrary()
                    toast("Downloaded ${item.title}")
                }.onFailure { err ->
                    outFile.delete()
                    catalogFailed[item.id] = err.message ?: "Download failed"
                    toast("Download failed")
                }
                renderDiscover()
            }
        }, "m7wall-catalog-dl").start()
    }

    // ---------------------------------------------------------------- library

    private fun renderLibrary() {
        if (!::libraryContainer.isInitialized) return
        libraryContainer.removeAllViews()
        cardViews.clear()
        activeBorders.clear()
        activeBadges.clear()

        val shown = if (favoritesOnly) config.library.filter { it.favorite } else config.library
        if (shown.isEmpty()) {
            libraryContainer.addView(text("No wallpapers yet - tap + to add.", 12f, R.color.m7_muted))
            return
        }
        val screenW = resources.displayMetrics.widthPixels
        val gap = dp(8)
        val cardW = (screenW - dp(18) * 2 - dp(10) * 2 - gap) / 2
        val cardH = cardW * 16 / 9
        for (chunk in shown.chunked(2)) {
            val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            chunk.forEachIndexed { index, item ->
                val card = buildWallpaperCard(item, cardW, cardH)
                val lp = LinearLayout.LayoutParams(cardW, cardH)
                if (index == 0 && chunk.size > 1) lp.marginEnd = gap
                row.addView(card, lp)
            }
            if (chunk.size == 1) row.addView(View(this), LinearLayout.LayoutParams(cardW, 1))
            libraryContainer.addView(row)
            libraryContainer.addView(spacer(8))
        }
        updateSelectionUi(config.currentId)
    }

    private fun buildWallpaperCard(item: WallpaperItem, widthPx: Int, heightPx: Int): FrameLayout {
        val card = FrameLayout(this).apply {
            background = roundedBg(getColor(R.color.m7_surface), dp(7))
            isClickable = true
            isFocusable = true
            clipToOutline = true
        }

        val art: View = if (item.kind == WallpaperKind.VIDEO) {
            ImageView(this).apply {
                scaleType = ImageView.ScaleType.CENTER_CROP
                ensureVideoThumbnail(item, this)
            }
        } else {
            ImageView(this).apply {
                scaleType = ImageView.ScaleType.CENTER_CROP
                val preview = File(filesDir, "previews/${item.id}.png")
                if (preview.isFile) {
                    loadThumbnailInto(this, preview.absolutePath)
                } else {
                    background = GradientDrawable(
                        GradientDrawable.Orientation.TL_BR,
                        shaderGradient(item.id)
                    )
                    queueShaderPreview(item, this, preview)
                }
            }
        }
        card.addView(art, FrameLayout.LayoutParams(-1, -1))

        card.addView(ImageView(this).apply {
            setImageResource(if (item.kind == WallpaperKind.VIDEO) R.drawable.ic_m7_play else R.drawable.ic_m7_star)
            imageTintList = ColorStateList.valueOf(Color.argb(210, 255, 255, 255))
        }, FrameLayout.LayoutParams(dp(20), dp(20), Gravity.CENTER))

        card.addView(View(this).apply {
            background = GradientDrawable(
                GradientDrawable.Orientation.BOTTOM_TOP,
                intArrayOf(0xE6000000.toInt(), 0x00000000)
            )
        }, FrameLayout.LayoutParams(-1, dp(52), Gravity.BOTTOM))

        card.addView(text(item.title, 10f, R.color.m7_text, bold = true).apply {
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
            setPadding(dp(7), 0, dp(7), dp(6))
        }, FrameLayout.LayoutParams(-1, -2, Gravity.BOTTOM))

        card.addView(TextView(this).apply {
            text = item.kind.label.uppercase()
            textSize = 7f
            letterSpacing = 0.08f
            setTextColor(Color.WHITE)
            setPadding(dp(5), dp(2), dp(5), dp(2))
            background = roundedBg(0x99000000.toInt(), dp(4))
        }, FrameLayout.LayoutParams(-2, -2, Gravity.TOP or Gravity.START).apply {
            setMargins(dp(6), dp(6), 0, 0)
        })

        val badge = TextView(this).apply {
            text = "● LIVE"
            textSize = 7f
            setTextColor(getColor(R.color.m7_ok))
            setPadding(dp(5), dp(2), dp(5), dp(2))
            background = roundedBg(0xCC000000.toInt(), dp(4))
            visibility = View.GONE
        }
        card.addView(badge, FrameLayout.LayoutParams(-2, -2, Gravity.TOP or Gravity.END).apply {
            setMargins(0, dp(6), dp(6), 0)
        })
        activeBadges[item.id] = badge

        val border = View(this).apply {
            background = borderBg(getColor(R.color.m7_accent), dp(7), dp(2))
            visibility = View.GONE
        }
        card.addView(border, FrameLayout.LayoutParams(-1, -1))
        activeBorders[item.id] = border

        card.setOnClickListener { selectWallpaper(item) }
        card.setOnLongClickListener {
            showItemOptions(item)
            true
        }
        cardViews[item.id] = card
        return card
    }

    private fun loadThumbnailInto(view: ImageView, path: String) {
        view.tag = path
        thumbExecutor.execute {
            val bitmap = runCatching { BitmapFactory.decodeFile(path) }.getOrNull() ?: return@execute
            runOnUiThread {
                if (isFinishing || isDestroyed) return@runOnUiThread
                if (view.tag == path) view.setImageBitmap(bitmap)
            }
        }
    }

    // Missing or suspiciously tiny (black) thumbnails are regenerated in the background.
    private fun ensureVideoThumbnail(item: WallpaperItem, view: ImageView) {
        val path = item.thumbPath
        if (path != null && File(path).isFile && File(path).length() > 3_000L) {
            loadThumbnailInto(view, path)
            return
        }
        val source = item.localPath ?: item.uri
        view.setBackgroundColor(getColor(R.color.m7_card))
        if (source == null) return
        thumbExecutor.execute {
            val newPath = store.generateVideoThumbnail(item.id, source) ?: return@execute
            runOnUiThread {
                if (isFinishing || isDestroyed) return@runOnUiThread
                config = config.copy(library = config.library.map {
                    if (it.id == item.id) it.copy(thumbPath = newPath) else it
                })
                store.save(config)
                loadThumbnailInto(view, newPath)
            }
        }
    }

    // Renders one offscreen frame of a shader once and caches it as the card preview.
    private fun queueShaderPreview(item: WallpaperItem, view: ImageView, outFile: File) {
        val key = "preview:${item.id}"
        view.tag = key
        thumbExecutor.execute {
            val frag = store.readShaderText(item) ?: return@execute
            val vert = runCatching {
                assets.open("shaders/fullscreen.vert").bufferedReader().use { it.readText() }
            }.getOrNull() ?: return@execute
            if (!ShaderPreview.render(vert, frag, outFile)) return@execute
            runOnUiThread {
                if (isFinishing || isDestroyed) return@runOnUiThread
                if (view.tag == key) loadThumbnailInto(view, outFile.absolutePath)
            }
        }
    }

    private fun shaderGradient(id: String): IntArray = when (id) {
        "ronin_storm" -> intArrayOf(0xFF141824.toInt(), 0xFFDC3038.toInt())
        "void_singularity" -> intArrayOf(0xFF0A0C16.toInt(), 0xFFF5A852.toInt())
        "koi_eclipse" -> intArrayOf(0xFF0A2022.toInt(), 0xFFEB5C34.toInt())
        else -> intArrayOf(0xFF1E293B.toInt(), 0xFF6366F1.toInt())
    }

    private fun openLiveWallpaperPicker() {
        val intent = Intent(WallpaperManager.ACTION_CHANGE_LIVE_WALLPAPER).apply {
            putExtra(
                WallpaperManager.EXTRA_LIVE_WALLPAPER_COMPONENT,
                ComponentName(this@MainActivity, M7WallpaperService::class.java)
            )
        }
        runCatching { startActivity(intent) }
            .onFailure { toast("Your launcher does not support the live wallpaper picker.") }
    }

    private fun isLiveWallpaperServiceActive(): Boolean = runCatching {
        val info = WallpaperManager.getInstance(this).wallpaperInfo
        info?.packageName == packageName
    }.getOrDefault(false)

    private fun selectWallpaper(item: WallpaperItem) {
        if (config.currentId == item.id && isLiveWallpaperServiceActive()) {
            beginApplyWithOverlay(item)
            return
        }
        beginApplyWithOverlay(item)
    }

    private fun beginApplyWithOverlay(item: WallpaperItem) {
        stopApplyPolling()
        activeApplyItem = item
        config = config.copy(currentId = item.id)
        store.setLastError(null)
        val nonce = store.requestApply(item.id)
        activeApplyNonce = nonce
        activeApplyStartMs = System.currentTimeMillis()
        store.save(config)
        refreshErrorBanner()
        updateSelectionUi(item.id)

        if (!isLiveWallpaperServiceActive()) {
            statusLabel.text = "Selected · ${item.title} (tap Set as Live Wallpaper)"
            applyingOverlay?.showNeedsPicker(item.title)
            return
        }

        statusLabel.text = "Applying · ${item.title}…"
        val initialPhase = if (item.kind == WallpaperKind.VIDEO) "Preparing video decoder…" else "Compiling GPU shader…"
        applyingOverlay?.showApplying(item.title, initialPhase)

        val timeoutMs = if (item.kind == WallpaperKind.VIDEO) 8500L else 4500L
        val poll = object : Runnable {
            override fun run() {
                if (isFinishing || isDestroyed || activeApplyNonce != nonce) return
                val receipt = store.getApplyReceipt()
                val elapsedMs = System.currentTimeMillis() - activeApplyStartMs
                if (receipt != null && receipt.nonce == nonce && receipt.id == item.id) {
                    when (receipt.status) {
                        "live" -> {
                            stopApplyPolling()
                            statusLabel.text = "Live · ${item.title}"
                            applyingOverlay?.showConfirmed(item.title)
                            return
                        }
                        "error" -> {
                            stopApplyPolling()
                            val err = receipt.error ?: "Renderer reported failure"
                            statusLabel.text = "Apply failed · $err"
                            applyingOverlay?.showFailed(item.title, err)
                            DiagnosticsClient.reportApplyFailure(applicationContext, config, "kind=${item.kind.name} err=$err")
                            return
                        }
                    }
                }
                if (elapsedMs > 1800L && elapsedMs <= 4200L) {
                    applyingOverlay?.updatePhase("Verifying live frame on screen…")
                } else if (elapsedMs > 4200L) {
                    applyingOverlay?.updatePhase("Waiting for display surface…")
                }
                if (elapsedMs >= timeoutMs) {
                    stopApplyPolling()
                    val reason = "Live confirmation timeout after ${timeoutMs}ms (kind=${item.kind.name})"
                    statusLabel.text = "Apply not confirmed"
                    applyingOverlay?.showFailed(item.title, "Engine did not confirm a live frame in time.")
                    DiagnosticsClient.reportApplyFailure(applicationContext, config, reason)
                    return
                }
                uiHandler.postDelayed(this, 110L)
            }
        }
        applyPollRunnable = poll
        uiHandler.postDelayed(poll, 120L)
    }

    private fun stopApplyPolling() {
        applyPollRunnable?.let { uiHandler.removeCallbacks(it) }
        applyPollRunnable = null
    }

    private fun updateSelectionUi(activeId: String) {
        activeBorders.forEach { (id, view) ->
            view.visibility = if (id == activeId) View.VISIBLE else View.GONE
        }
        activeBadges.forEach { (id, view) ->
            view.visibility = if (id == activeId) View.VISIBLE else View.GONE
        }
    }

    private fun showItemOptions(item: WallpaperItem) {
        val actions = mutableListOf("Rename", if (item.favorite) "Remove favorite" else "Favorite")
        if (item.kind != WallpaperKind.BUILTIN) actions.add("Delete")
        AlertDialog.Builder(this)
            .setTitle(item.title)
            .setItems(actions.toTypedArray()) { _, which ->
                when (actions[which]) {
                    "Rename" -> showRenameDialog(item)
                    "Favorite", "Remove favorite" -> {
                        config = config.copy(library = config.library.map {
                            if (it.id == item.id) it.copy(favorite = !it.favorite) else it
                        })
                        store.save(config)
                        renderLibrary()
                    }
                    "Delete" -> {
                        store.deleteItemFiles(item)
                        val remaining = config.library.filterNot { it.id == item.id }
                        val nextId = if (config.currentId == item.id) "ronin_storm" else config.currentId
                        config = config.copy(library = remaining, currentId = nextId)
                        store.save(config)
                        renderLibrary()
                    }
                }
            }
            .show()
    }

    private fun showRenameDialog(item: WallpaperItem) {
        val input = EditText(this).apply {
            setText(item.title)
            setTextColor(getColor(R.color.m7_text))
        }
        AlertDialog.Builder(this)
            .setTitle("Rename wallpaper")
            .setView(input)
            .setPositiveButton("Save") { _, _ ->
                val clean = input.text.toString().trim().take(80)
                if (clean.isNotEmpty()) {
                    config = config.copy(library = config.library.map {
                        if (it.id == item.id) it.copy(title = clean) else it
                    })
                    store.save(config)
                    renderLibrary()
                }
            }
            .setNegativeButton("Cancel", null)
            .show()
    }

    // ---------------------------------------------------------------- import

    private fun importUris(uris: List<Uri>, kind: WallpaperKind) {
        val batch = uris.distinct().take(20)
        if (batch.isEmpty()) return
        statusLabel.text = "Importing ${batch.size} file(s)…"
        Thread({
            val added = mutableListOf<WallpaperItem>()
            var failed = 0
            var tooLarge = 0
            val isLowEnd = VideoOptimizer.isLowEndDevice(applicationContext)
            val dm = resources.displayMetrics
            val maxLongSide = WallpaperStore.resolveTargetMaxLongSide(dm.widthPixels, dm.heightPixels, isLowEnd)
            val targetFps = if (isLowEnd) 30 else 60
            for (uri in batch) {
                runCatching {
                    store.persistUriPermission(uri)
                    val rawName = queryDisplayName(uri)
                        ?: if (kind == WallpaperKind.VIDEO) "Video" else "Shader"
                    if (kind == WallpaperKind.SHADER && !isValidShaderUri(uri, rawName)) {
                        throw IllegalArgumentException("Unsupported or invalid shader file")
                    }
                    val title = rawName.substringBeforeLast('.').take(80).ifBlank { rawName }
                    val id = "wp_${UUID.randomUUID().toString().replace("-", "").take(12)}"
                    val localPath = store.copyToPrivateStorage(id, uri, kind, rawName)
                        ?: throw IllegalStateException("Copy failed")
                    var rotationDegrees = 0
                    if (kind == WallpaperKind.VIDEO) {
                        val meta = VideoOptimizer.probe(applicationContext, uri)
                        rotationDegrees = meta.rotationDegrees
                        if (WallpaperStore.shouldOptimizeVideo(
                                meta.width, meta.height, maxLongSide, isLowEnd, meta.fps
                            )
                        ) {
                            runOnUiThread {
                                if (!isFinishing && !isDestroyed) {
                                    statusLabel.text = "Optimizing video for smooth playback…"
                                }
                            }
                            val (capW, capH) = WallpaperStore.computeVideoCapDimensions(
                                meta.width, meta.height, maxLongSide
                            )
                            val srcFile = File(localPath)
                            val optimized = VideoOptimizer.optimizeToMp4(
                                srcFile = srcFile,
                                outFile = srcFile,
                                targetW = capW,
                                targetH = capH,
                                targetFps = targetFps,
                                rotationDegrees = meta.rotationDegrees,
                            )
                            if (!optimized && maxOf(meta.width, meta.height) > 2160) {
                                // Refuse raw 4K clips that would freeze low-end phones.
                                srcFile.delete()
                                tooLarge++
                                throw IllegalStateException("4K video could not be optimized")
                            }
                            if (optimized) {
                                rotationDegrees = meta.rotationDegrees
                            }
                        }
                    }
                    val thumbPath = if (kind == WallpaperKind.VIDEO) {
                        store.generateVideoThumbnail(id, localPath)
                    } else null
                    added += WallpaperItem(
                        id = id,
                        title = title,
                        kind = kind,
                        uri = uri.toString(),
                        localPath = localPath,
                        thumbPath = thumbPath,
                        rotationDegrees = rotationDegrees,
                    )
                }.onFailure { failed++ }
            }
            runOnUiThread {
                if (isFinishing || isDestroyed) return@runOnUiThread
                if (added.isNotEmpty()) {
                    config = config.copy(
                        library = config.library + added,
                        currentId = added.first().id,
                    )
                    store.save(config)
                    renderLibrary()
                    statusLabel.text = buildString {
                        append("Added ${added.size} wallpaper(s)")
                        if (failed > 0) append(" · $failed failed")
                    }
                } else {
                    statusLabel.text = if (tooLarge > 0) {
                        "4K video too heavy for this device — try a 1080p/720p clip"
                    } else {
                        "Import failed · unsupported or unreadable file"
                    }
                }
            }
        }, "m7wall-import").start()
    }

    private fun queryDisplayName(uri: Uri): String? = runCatching {
        contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) c.getString(0) else null
        }
    }.getOrNull()

    private fun isValidShaderUri(uri: Uri, rawName: String): Boolean {
        val ext = rawName.substringAfterLast('.', "").lowercase()
        if (ext != "frag" && ext != "glsl" && ext != "txt") return false
        return runCatching {
            contentResolver.openInputStream(uri)?.use { stream ->
                val buf = ByteArray(64 * 1024)
                var total = 0
                var sawNonWhitespace = false
                while (true) {
                    val n = stream.read(buf)
                    if (n <= 0) break
                    total += n
                    if (total > 2 * 1024 * 1024) return@use false
                    for (i in 0 until n) {
                        val b = buf[i]
                        if (b == 0.toByte()) return@use false
                        if (!sawNonWhitespace && b != ' '.code.toByte() &&
                            b != '\n'.code.toByte() && b != '\r'.code.toByte() &&
                            b != '\t'.code.toByte()
                        ) {
                            sawNonWhitespace = true
                        }
                    }
                }
                total > 0 && sawNonWhitespace
            } ?: false
        }.getOrDefault(false)
    }

    // ---------------------------------------------------------------- settings

    private fun openSettings() {
        if (settingsOpen) return
        settingsOpen = true
        ensureSettings()
        rebuildSettingsContent()
        val overlay = settingsOverlay ?: return
        val sheet = settingsSheet ?: return
        overlay.visibility = View.VISIBLE
        overlay.alpha = 0f
        sheet.translationY = resources.displayMetrics.heightPixels.toFloat()
        overlay.animate().alpha(1f).setDuration(200).start()
        sheet.animate().translationY(0f).setDuration(320)
            .setInterpolator(DecelerateInterpolator()).start()
    }

    private fun closeSettings() {
        if (!settingsOpen) return
        settingsOpen = false
        val overlay = settingsOverlay ?: return
        val sheet = settingsSheet ?: return
        sheet.animate().translationY(resources.displayMetrics.heightPixels.toFloat())
            .setDuration(230).setInterpolator(AccelerateInterpolator()).start()
        overlay.animate().alpha(0f).setDuration(230).withEndAction {
            if (!settingsOpen) overlay.visibility = View.GONE
        }.start()
    }

    private fun ensureSettings() {
        if (settingsOverlay != null) return
        val overlay = FrameLayout(this).apply {
            visibility = View.GONE
            setBackgroundColor(0xB3000000.toInt())
            isClickable = true
            setOnClickListener { closeSettings() }
        }
        val sheet = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            isClickable = true
            background = GradientDrawable().apply {
                setColor(getColor(R.color.m7_bg))
                cornerRadii = floatArrayOf(
                    dp(7).toFloat(), dp(7).toFloat(),
                    dp(7).toFloat(), dp(7).toFloat(),
                    0f, 0f, 0f, 0f
                )
            }
            setPadding(dp(18), dp(10), dp(18), dp(18))
        }
        ViewCompat.setOnApplyWindowInsetsListener(sheet) { view, insets ->
            val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars())
            view.setPadding(dp(18), dp(10) + bars.top, dp(18), dp(18) + bars.bottom)
            insets
        }
        sheet.addView(View(this).apply {
            background = roundedBg(getColor(R.color.m7_border), dp(2))
        }, LinearLayout.LayoutParams(dp(36), dp(4)).apply { gravity = Gravity.CENTER_HORIZONTAL })
        val topRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, dp(10), 0, dp(8))
        }
        topRow.addView(text("Settings", 20f, R.color.m7_text, bold = true, font = FONT_DISPLAY),
            LinearLayout.LayoutParams(0, -2, 1f))
        topRow.addView(iconButton(R.drawable.ic_m7_close) { closeSettings() },
            LinearLayout.LayoutParams(dp(34), dp(34)))
        sheet.addView(topRow)
        val scroll = ScrollView(this)
        val content = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        scroll.addView(content)
        sheet.addView(scroll, LinearLayout.LayoutParams(-1, 0, 1f))
        overlay.addView(sheet, FrameLayout.LayoutParams(-1, -1, Gravity.BOTTOM))
        rootFrame.addView(overlay, FrameLayout.LayoutParams(-1, -1))
        settingsOverlay = overlay
        settingsSheet = sheet
        settingsContent = content
    }

    private fun rebuildSettingsContent() {
        val content = settingsContent ?: return
        content.removeAllViews()

        if (!config.diagnosticsPromptShown) {
            val prompt = cardContainer()
            prompt.addView(cardTitle("Help improve M7Wallpaper?"))
            prompt.addView(text(
                "Optional anonymous version & crash counts (OFF by default). " +
                    "Never sends video names, URIs or screenshots.",
                11f, R.color.m7_muted
            ))
            prompt.addView(spacer(8))
            val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            row.addView(primaryButton("Enable") {
                config = config.copy(diagnosticsEnabled = true, diagnosticsPromptShown = true)
                store.save(config)
                DiagnosticsClient.syncHeartbeatIfEnabled(this, config)
                DiagnosticsClient.syncPendingCrashIfEnabled(this, config)
                rebuildSettingsContent()
            }, LinearLayout.LayoutParams(0, -2, 1f).apply { marginEnd = dp(8) })
            row.addView(secondaryButton("No thanks") {
                config = config.copy(diagnosticsEnabled = false, diagnosticsPromptShown = true)
                store.save(config)
                rebuildSettingsContent()
            }, LinearLayout.LayoutParams(0, -2, 1f))
            prompt.addView(row)
            content.addView(prompt)
            content.addView(spacer(10))
        }

        content.addView(sectionTitle("Visuals"))
        val visuals = cardContainer()
        visuals.addView(text("Shader speed", 12f, R.color.m7_muted))
        visuals.addView(SeekBar(this).apply {
            max = 29
            progress = ((config.shaderSpeed - 0.1f) * 10f).toInt().coerceIn(0, 29)
            setOnSeekBarChangeListener(simpleSeek { value ->
                config = config.copy(shaderSpeed = 0.1f + value / 10f)
                store.save(config)
            })
        })
        visuals.addView(spacer(4))
        visuals.addView(text("Shader tint", 12f, R.color.m7_muted))
        visuals.addView(tintPresetsRow())
        content.addView(visuals)
        content.addView(spacer(10))

        content.addView(sectionTitle("System"))
        content.addView(cardContainer().apply {
            addView(toggle("Pause on Battery Saver", config.pauseOnBatterySaver) {
                config = config.copy(pauseOnBatterySaver = it)
                store.save(config)
            })
        })
        content.addView(spacer(10))

        content.addView(sectionTitle("Updates"))
        val updates = cardContainer()
        updates.addView(toggle("Auto-check updates", config.autoUpdate) {
            config = config.copy(autoUpdate = it)
            store.save(config)
        })
        checkUpdatesBtn = secondaryButton(if (updateBusy) "Checking…" else "Check for updates") {
            runUpdateCheck(manual = true)
        }.apply {
            isEnabled = !updateBusy
        }
        checkUpdatesBtn?.let {
            updates.addView(it, LinearLayout.LayoutParams(-1, -2).apply { topMargin = dp(6) })
        }
        val initialStatus = updateStatusMessage
            ?: "Installed: v${UpdateChecker.currentVersionName(this)}"
        updateStatusLabel = text(initialStatus, 11f, updateStatusColorRes).apply {
            setPadding(dp(2), dp(6), dp(2), 0)
        }
        updateStatusLabel?.let { updates.addView(it) }
        updateBanner = cardContainer(highlighted = true).apply {
            visibility = if (pendingUpdate != null) View.VISIBLE else View.GONE
        }
        updateText = text(updateMessage ?: "", 12f, R.color.m7_text, bold = true)
        updateBanner?.addView(updateText)
        updateBanner?.addView(spacer(6))
        val updateBtns = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        updateActionBtn = primaryButton("Download & Install") {
            val ready = downloadedApk
            val info = pendingUpdate
            if (ready != null && ready.isFile) {
                triggerApkInstall(ready)
            } else if (info != null) {
                startUpdateDownload(info)
            }
        }
        updateOpenBtn = secondaryButton("Open release") {
            pendingUpdate?.let { UpdateChecker.openReleasePage(this, it.releaseUrl) }
        }
        updateBtns.addView(updateActionBtn, LinearLayout.LayoutParams(0, -2, 1f).apply { marginEnd = dp(8) })
        updateBtns.addView(updateOpenBtn, LinearLayout.LayoutParams(0, -2, 1f))
        updateBanner?.addView(updateBtns)
        updateBanner?.let {
            updates.addView(it, LinearLayout.LayoutParams(-1, -2).apply { topMargin = dp(8) })
        }
        content.addView(updates)
        content.addView(spacer(10))

        content.addView(sectionTitle("Privacy"))
        content.addView(cardContainer().apply {
            addView(toggle("Share anonymous diagnostics", config.diagnosticsEnabled) { checked ->
                config = config.copy(diagnosticsEnabled = checked, diagnosticsPromptShown = true)
                store.save(config)
                if (checked) {
                    DiagnosticsClient.syncHeartbeatIfEnabled(this@MainActivity, config)
                    DiagnosticsClient.syncPendingCrashIfEnabled(this@MainActivity, config)
                }
            })
        })
        content.addView(spacer(10))

        content.addView(sectionTitle("Tools"))
        val tools = cardContainer()
        tools.addView(secondaryButton("Copy bug report") {
            val report = store.buildRedactedReport(config, null)
            val clip = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            clip.setPrimaryClip(ClipData.newPlainText("M7Wallpaper Report", report))
            toast("Copied redacted report")
        }, LinearLayout.LayoutParams(-1, -2))
        tools.addView(spacer(6))
        tools.addView(secondaryButton("Add shader file") {
            pickShadersLauncher.launch("*/*")
        }, LinearLayout.LayoutParams(-1, -2))
        tools.addView(spacer(6))
        tools.addView(secondaryButton("Open live wallpaper picker") {
            runCatching {
                startActivity(Intent(WallpaperManager.ACTION_CHANGE_LIVE_WALLPAPER).apply {
                    putExtra(
                        WallpaperManager.EXTRA_LIVE_WALLPAPER_COMPONENT,
                        ComponentName(this@MainActivity, M7WallpaperService::class.java)
                    )
                })
            }
        }, LinearLayout.LayoutParams(-1, -2))
        content.addView(tools)
        content.addView(spacer(10))

        content.addView(sectionTitle("About"))
        content.addView(cardContainer().apply {
            addView(text("M7Wallpaper Android", 13f, R.color.m7_text, bold = true))
            addView(text("v${UpdateChecker.currentVersionName(this@MainActivity)} · GLES 3.0 + MediaPlayer",
                11f, R.color.m7_muted))
            addView(text("Windows is the stable release; Android is a preview track.",
                11f, R.color.m7_muted).apply { setPadding(0, dp(4), 0, 0) })
        })
    }

    private fun tintPresetsRow(): LinearLayout {
        val presets = intArrayOf(
            0xFFFFFFFF.toInt(),
            0xFFA78BFA.toInt(),
            0xFF38BDF8.toInt(),
            0xFFFB923C.toInt(),
            0xFFF472B6.toInt(),
        )
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, dp(8), 0, 0)
        }
        presets.forEach { color ->
            val selected = config.tintColor == color
            val dot = View(this).apply {
                background = GradientDrawable().apply {
                    setColor(color)
                    shape = GradientDrawable.OVAL
                    if (selected) setStroke(dp(2), getColor(R.color.m7_accent))
                }
                isClickable = true
                setOnClickListener {
                    config = config.copy(tintColor = color)
                    store.save(config)
                    rebuildSettingsContent()
                }
            }
            row.addView(dot, LinearLayout.LayoutParams(dp(26), dp(26)).apply { marginEnd = dp(10) })
        }
        return row
    }

    // ---------------------------------------------------------------- updates

    private fun runUpdateCheck(manual: Boolean) {
        if (updateBusy) return
        updateBusy = true
        checkUpdatesBtn?.isEnabled = false
        checkUpdatesBtn?.text = "Checking…"
        if (manual) {
            statusLabel.text = "Checking GitHub releases…"
            setUpdateStatus("Checking GitHub releases…", R.color.m7_muted)
        }
        val appCtx = applicationContext
        Thread({
            val result = UpdateChecker.checkLatest(appCtx)
            runOnUiThread {
                updateBusy = false
                if (isFinishing || isDestroyed) return@runOnUiThread
                checkUpdatesBtn?.isEnabled = true
                checkUpdatesBtn?.text = "Check for updates"
                when (result) {
                    is UpdateChecker.CheckResult.Available -> {
                        if (!manual && UpdateChecker.recentlyFailed(appCtx, result.info.version)) {
                            return@runOnUiThread
                        }
                        pendingUpdate = result.info
                        downloadedApk = null
                        setUpdateStatus("Update v${result.info.version} available", R.color.m7_ok)
                        setUpdateMessage("Update available: v${result.info.version} (${result.info.assetName})")
                        updateActionBtn?.text = "Download & Install"
                        updateActionBtn?.isEnabled = true
                        updateBanner?.visibility = View.VISIBLE
                        statusLabel.text = "Update v${result.info.version} available"
                    }
                    is UpdateChecker.CheckResult.UpToDate -> {
                        val ver = UpdateChecker.currentVersionName(appCtx)
                        if (manual) {
                            statusLabel.text = "Up to date (v$ver)"
                            setUpdateStatus("✓ You are up to date (v$ver)", R.color.m7_ok)
                        } else if (updateStatusMessage == null) {
                            setUpdateStatus("✓ Up to date (v$ver)", R.color.m7_ok)
                        }
                    }
                    is UpdateChecker.CheckResult.Error -> {
                        if (manual) {
                            val msg = "Update check failed: ${result.message}"
                            statusLabel.text = msg
                            setUpdateStatus(msg, R.color.m7_warn)
                        }
                    }
                }
            }
        }, "m7wall-update-check").start()
    }

    private fun startUpdateDownload(info: UpdateChecker.UpdateInfo) {
        if (updateBusy) return
        updateBusy = true
        updateActionBtn?.isEnabled = false
        checkUpdatesBtn?.isEnabled = false
        val appCtx = applicationContext
        UpdateChecker.recordAttempt(appCtx, info.version)
        setUpdateStatus("Downloading v${info.version}…", R.color.m7_muted)
        Thread({
            try {
                val file = UpdateChecker.downloadAndVerify(appCtx, info) { done, total ->
                    val doneMb = done / (1024.0 * 1024.0)
                    val totalMb = total / (1024.0 * 1024.0)
                    runOnUiThread {
                        if (!isFinishing && !isDestroyed) {
                            setUpdateMessage("Downloading v${info.version} (%.1f / %.1f MB)…".format(doneMb, totalMb))
                        }
                    }
                }
                runOnUiThread {
                    updateBusy = false
                    if (isFinishing || isDestroyed) return@runOnUiThread
                    downloadedApk = file
                    updateActionBtn?.isEnabled = true
                    updateActionBtn?.text = "Install Update"
                    checkUpdatesBtn?.isEnabled = true
                    setUpdateStatus("✓ Download verified (SHA-256). Ready to install.", R.color.m7_ok)
                    setUpdateMessage("v${info.version} verified (SHA-256). Ready to install.")
                    triggerApkInstall(file)
                }
            } catch (e: Exception) {
                runOnUiThread {
                    updateBusy = false
                    if (isFinishing || isDestroyed) return@runOnUiThread
                    updateActionBtn?.isEnabled = true
                    checkUpdatesBtn?.isEnabled = true
                    val msg = e.message?.take(120) ?: "Download failed"
                    setUpdateStatus("Update failed: $msg", R.color.m7_warn)
                    setUpdateMessage("Update failed: $msg")
                    statusLabel.text = "Update failed: $msg"
                }
            }
        }, "m7wall-update-dl").start()
    }

    private fun setUpdateMessage(message: String) {
        updateMessage = message
        updateText?.text = message
    }

    private fun setUpdateStatus(message: String, colorRes: Int) {
        updateStatusMessage = message
        updateStatusColorRes = colorRes
        updateStatusLabel?.text = message
        updateStatusLabel?.setTextColor(getColor(colorRes))
    }

    private fun triggerApkInstall(file: File) {
        when (val res = UpdateChecker.installApk(this, file)) {
            is UpdateChecker.InstallResult.Launched -> {
                statusLabel.text = "Installer opened"
                setUpdateStatus("Installer opened", R.color.m7_ok)
            }
            is UpdateChecker.InstallResult.NeedsPermission -> {
                val msg = "Allow 'Install unknown apps', then tap Install Update"
                statusLabel.text = msg
                setUpdateStatus(msg, R.color.m7_warn)
                toast("Enable Install unknown apps for M7Wallpaper")
            }
            is UpdateChecker.InstallResult.Error -> {
                val msg = "Install failed: ${res.message}"
                statusLabel.text = msg
                setUpdateStatus(msg, R.color.m7_warn)
            }
        }
    }

    // ---------------------------------------------------------------- helpers

    private fun refreshErrorBanner() {
        val lastErr = store.getLastError()
        if (lastErr.isNullOrBlank()) {
            errorBanner.visibility = View.GONE
        } else {
            errorBanner.text = "Last engine notice: $lastErr"
            errorBanner.visibility = View.VISIBLE
        }
    }

    private fun cardContainer(highlighted: Boolean = false): LinearLayout = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL
        background = GradientDrawable().apply {
            setColor(getColor(R.color.m7_card))
            cornerRadius = dp(7).toFloat()
            setStroke(
                dp(if (highlighted) 2 else 1),
                getColor(if (highlighted) R.color.m7_accent else R.color.m7_border)
            )
        }
        setPadding(dp(12), dp(10), dp(12), dp(10))
    }

    private fun cardTitle(value: String): TextView = TextView(this).apply {
        text = value
        textSize = 15f
        setTextColor(getColor(R.color.m7_text))
        typeface = Typeface.create(FONT_DISPLAY, Typeface.NORMAL)
        setPadding(0, 0, 0, dp(4))
    }

    private fun sectionTitle(value: String): TextView = TextView(this).apply {
        text = value.uppercase()
        textSize = 9f
        letterSpacing = 0.16f
        setTextColor(getColor(R.color.m7_muted))
        typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        setPadding(0, dp(8), 0, dp(6))
    }

    private fun updateFavoritesButtonUi() {
        val btn = favButton ?: return
        val icon = favIcon ?: return
        if (favoritesOnly) {
            btn.background = roundedBg(getColor(R.color.m7_accent), dp(6))
            icon.imageTintList = ColorStateList.valueOf(Color.WHITE)
        } else {
            btn.background = roundedBg(getColor(R.color.m7_surface), dp(6))
            icon.imageTintList = ColorStateList.valueOf(getColor(R.color.m7_text))
        }
    }

    private fun iconButton(iconRes: Int, onClick: () -> Unit): FrameLayout {
        val btn = FrameLayout(this).apply {
            background = roundedBg(getColor(R.color.m7_surface), dp(6))
            isClickable = true
            isFocusable = true
        }
        btn.addView(ImageView(this).apply {
            setImageResource(iconRes)
            imageTintList = ColorStateList.valueOf(getColor(R.color.m7_text))
        }, FrameLayout.LayoutParams(dp(17), dp(17), Gravity.CENTER))
        btn.setOnClickListener { view ->
            view.animate().scaleX(0.92f).scaleY(0.92f).setDuration(80).withEndAction {
                view.animate().scaleX(1f).scaleY(1f).setDuration(120).start()
            }.start()
            onClick()
        }
        return btn
    }

    private fun chip(label: String, selected: Boolean, onClick: () -> Unit): TextView = TextView(this).apply {
        text = label
        textSize = 10.5f
        setTextColor(if (selected) Color.WHITE else getColor(R.color.m7_muted))
        background = if (selected) {
            roundedBg(getColor(R.color.m7_accent), dp(5))
        } else {
            borderBg(getColor(R.color.m7_border), dp(5), dp(1))
        }
        setPadding(dp(9), dp(5), dp(9), dp(5))
        isClickable = true
        setOnClickListener { view ->
            view.animate().scaleX(0.95f).scaleY(0.95f).setDuration(70).withEndAction {
                view.animate().scaleX(1f).scaleY(1f).setDuration(90).start()
            }.start()
            onClick()
        }
    }

    private fun primaryButton(label: String, onClick: () -> Unit): Button = Button(this).apply {
        text = label
        isAllCaps = false
        setTextColor(Color.WHITE)
        textSize = 13f
        background = GradientDrawable(GradientDrawable.Orientation.TL_BR, intArrayOf(
            getColor(R.color.m7_accent), getColor(R.color.m7_accent_soft)
        )).apply { cornerRadius = dp(6).toFloat() }
        setPadding(dp(12), dp(7), dp(12), dp(7))
        minWidth = 0
        minimumWidth = 0
        setOnClickListener { onClick() }
    }

    private fun secondaryButton(label: String, onClick: () -> Unit): Button = Button(this).apply {
        text = label
        isAllCaps = false
        setTextColor(getColor(R.color.m7_text))
        textSize = 12f
        background = borderBg(getColor(R.color.m7_border), dp(6), dp(1)).apply {
            setColor(getColor(R.color.m7_surface))
        }
        setPadding(dp(10), dp(6), dp(10), dp(6))
        minWidth = 0
        minimumWidth = 0
        setOnClickListener { onClick() }
    }

    private fun toggle(label: String, checked: Boolean, onChanged: (Boolean) -> Unit): Switch =
        Switch(this).apply {
            text = label
            textSize = 12f
            isChecked = checked
            setTextColor(getColor(R.color.m7_text))
            setPadding(0, dp(5), 0, dp(5))
            setOnCheckedChangeListener { _, isChecked -> onChanged(isChecked) }
        }

    private fun simpleSeek(onChange: (Int) -> Unit): SeekBar.OnSeekBarChangeListener =
        object : SeekBar.OnSeekBarChangeListener {
            override fun onProgressChanged(sb: SeekBar?, progress: Int, fromUser: Boolean) {
                if (fromUser) onChange(progress)
            }
            override fun onStartTrackingTouch(sb: SeekBar?) = Unit
            override fun onStopTrackingTouch(sb: SeekBar?) = Unit
        }

    private fun text(
        value: String,
        sizeSp: Float,
        colorRes: Int,
        bold: Boolean = false,
        font: String? = null,
    ): TextView = TextView(this).apply {
        text = value
        textSize = sizeSp
        setTextColor(getColor(colorRes))
        typeface = Typeface.create(font ?: if (bold) "sans-serif-medium" else "sans-serif", Typeface.NORMAL)
        if (bold) setTypeface(typeface, Typeface.BOLD)
    }

    private fun roundedBg(color: Int, radius: Int): GradientDrawable = GradientDrawable().apply {
        setColor(color)
        cornerRadius = radius.toFloat()
    }

    private fun borderBg(color: Int, radius: Int, stroke: Int): GradientDrawable = GradientDrawable().apply {
        setColor(Color.TRANSPARENT)
        cornerRadius = radius.toFloat()
        setStroke(stroke, color)
    }

    private fun spacer(heightDp: Int): View = View(this).apply {
        layoutParams = LinearLayout.LayoutParams(-1, dp(heightDp))
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()

    private fun toast(message: String) {
        Toast.makeText(this, message, Toast.LENGTH_SHORT).show()
    }

    companion object {
        private const val FONT_DISPLAY = "sans-serif-black"
    }
}
