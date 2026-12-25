package com.m7wall.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class WallpaperStoreTest {

    @Test
    fun sanitizeRestoresBuiltinsAndClampsSpeed() {
        val dirty = AppConfig(
            currentId = "nonexistent",
            shaderSpeed = 99f,
            library = listOf(
                WallpaperItem(id = "bad id!", title = "x", kind = WallpaperKind.VIDEO),
                WallpaperItem(
                    id = "saved_1",
                    title = "Saved Video",
                    kind = WallpaperKind.VIDEO,
                    localPath = "/data/user/0/com.m7wall.android/files/wallpapers/saved_1.mp4",
                ),
            ),
        )
        val clean = WallpaperStore.sanitizeConfig(dirty)
        assertEquals("ronin_storm", clean.currentId)
        assertEquals(3.0f, clean.shaderSpeed, 0.001f)
        assertEquals(4, clean.library.size)
        val saved = clean.library.first { it.id == "saved_1" }
        assertEquals(saved.localPath, saved.playbackSource())
    }

    @Test
    fun redactRemovesUrisPathsAndFileNames() {
        val raw = "Failed content://com.android/doc/99 at /storage/emulated/0/clip.mp4"
        val redacted = WallpaperStore.redactUserText(raw)
        assertFalse(redacted.contains("clip.mp4"))
        assertFalse(redacted.contains("content://"))
        assertFalse(redacted.contains("/storage"))
    }

    @Test
    fun diagnosticsUrlValidatorLocksHosts() {
        assertTrue(
            DiagnosticsClient.isTrustedTelemetryUrl(
                "https://firestore.googleapis.com/v1/projects/p/databases/d/documents:commit"
            )
        )
        assertFalse(DiagnosticsClient.isTrustedTelemetryUrl("http://firestore.googleapis.com/v1"))
        assertFalse(DiagnosticsClient.isTrustedTelemetryUrl("https://evil.example/v1"))
        assertTrue(
            DiagnosticsClient.isTrustedReleaseUrl(
                "https://api.github.com/repos/aamir-dev7/M7Wall/releases/latest"
            )
        )
    }

    @Test
    fun computeGeometryMatchesScalingModes() {
        val (sx, sy) = WallpaperStore.computeGeometry(1080, 1920, 1920, 1080, ScalingMode.STRETCH)
        assertEquals(1f, sx, 0.001f)
        assertEquals(1f, sy, 0.001f)
    }

    @Test
    fun updaterChecksTagsChecksumsAndHosts() {
        assertEquals(
            UpdateChecker.Version(0, 2, 1),
            UpdateChecker.parseVersion("android-v0.2.1")
        )
        assertEquals(null, UpdateChecker.parseVersion("android-v0.2.1-rc1"))
        val digest = "a".repeat(64)
        assertEquals(
            digest,
            UpdateChecker.parseChecksum("$digest  ./app-debug.apk\n", "app-debug.apk")
        )
        assertTrue(
            UpdateChecker.isTrustedUrl(
                "https://api.github.com/repos/aamir-dev7/M7Wall/releases?per_page=20"
            )
        )
        assertFalse(UpdateChecker.isTrustedUrl("http://github.com/a/b.apk"))
        assertFalse(UpdateChecker.isTrustedUrl("https://evil.example/app.apk"))
    }

    @Test
    fun safeExtensionsAndGpuVendorNormalization() {
        assertEquals("webm", WallpaperStore.safeExtensionFor(WallpaperKind.VIDEO, "loop.WEBM"))
        assertEquals("mp4", WallpaperStore.safeExtensionFor(WallpaperKind.VIDEO, "clip.exe"))
        assertEquals("glsl", WallpaperStore.safeExtensionFor(WallpaperKind.SHADER, "sky.glsl"))
        assertEquals("frag", WallpaperStore.safeExtensionFor(WallpaperKind.SHADER, "sky.txt"))
        assertEquals("qualcomm", WallpaperStore.normalizeGpuVendor("Qualcomm"))
        assertEquals("arm_mali", WallpaperStore.normalizeGpuVendor("ARM Mali-G710"))
        assertEquals("unknown", WallpaperStore.normalizeGpuVendor(null))
        assertEquals("other", WallpaperStore.normalizeGpuVendor("Imagination PowerVR"))
    }

    @Test
    fun videoCapDimensionsAndLowEndRules() {
        assertEquals(1280, WallpaperStore.resolveTargetMaxLongSide(1600, 720, isLowEnd = true))
        assertEquals(1920, WallpaperStore.resolveTargetMaxLongSide(2400, 1080, isLowEnd = false))
        assertEquals(1280 to 720, WallpaperStore.computeVideoCapDimensions(3840, 2160, 1280))
        assertEquals(720 to 1280, WallpaperStore.computeVideoCapDimensions(2160, 3840, 1280))
        assertEquals(1080 to 1080, WallpaperStore.computeVideoCapDimensions(1080, 1080, 1280))
        assertTrue(WallpaperStore.shouldOptimizeVideo(3840, 2160, 1280, isLowEnd = true, fps = 30f))
        assertTrue(WallpaperStore.shouldOptimizeVideo(1280, 720, 1280, isLowEnd = true, fps = 60f))
        assertFalse(WallpaperStore.shouldOptimizeVideo(1280, 720, 1280, isLowEnd = true, fps = 30f))
    }

    @Test
    fun formatsAndroid9QualcommDecoderErrorsClearly() {
        assertTrue(VideoSurfaceRenderer.formatDecoderError(100, 1).contains("100/1"))
        assertTrue(VideoSurfaceRenderer.formatDecoderError(1, -22).contains("720p H.264"))
        assertTrue(VideoSurfaceRenderer.formatDecoderError(1, -1004).contains("Video decoder error"))
    }
}
