package com.m7wall.android

import kotlin.math.PI
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.hypot
import kotlin.math.sin
import kotlin.random.Random

/**
 * Lightweight interactive samurai arena simulation backing `shaders/ronin_storm.frag`.
 * Matches the uniform contract of Windows `M7Arena` / Linux `ArenaUniforms`.
 */
class RoninArena {

    companion object {
        const val MAX_ENEMIES = 16
        const val MAX_SLASHES = 8
        const val MAX_SPARKS = 12
        private const val FLOOR_Y = -0.10f

        fun demoUniforms(): Uniforms {
            val u = Uniforms()
            u.hero[0] = -0.02f; u.hero[1] = FLOOR_Y; u.hero[2] = 0.0f; u.hero[3] = 0.65f
            u.heroAnim[0] = 0.72f; u.heroAnim[1] = 0.25f; u.heroAnim[2] = 0.55f; u.heroAnim[3] = 0.12f
            u.camera[2] = 0.22f; u.camera[3] = 0.18f
            u.enemies[0] = 0.20f; u.enemies[1] = FLOOR_Y; u.enemies[2] = 1f; u.enemies[3] = 1.2f
            u.enemyMeta[0] = -1f; u.enemyMeta[2] = 1.0f; u.enemyMeta[3] = 0.4f
            u.enemies[4] = -0.22f; u.enemies[5] = FLOOR_Y; u.enemies[6] = 2f; u.enemies[7] = 0.6f
            u.enemyMeta[4] = 1f; u.enemyMeta[6] = 1.15f; u.enemyMeta[7] = 0.3f
            u.enemies[8] = 0.32f; u.enemies[9] = FLOOR_Y; u.enemies[10] = 3f; u.enemies[11] = 0.25f
            u.enemyMeta[8] = 0.8f; u.enemyMeta[9] = 0.5f; u.enemyMeta[10] = 1.0f
            u.slashes[0] = 0.02f; u.slashes[1] = FLOOR_Y + 0.04f; u.slashes[2] = 0.18f; u.slashes[3] = 0.22f
            u.slashMeta[0] = 1.15f; u.slashMeta[1] = 0.25f; u.slashMeta[2] = 1.0f; u.slashMeta[3] = 1.0f
            u.sparks[0] = 0.18f; u.sparks[1] = FLOOR_Y + 0.03f; u.sparks[2] = 0.45f; u.sparks[3] = 0.25f
            return u
        }
    }

    class Uniforms {
        val hero = FloatArray(4)
        val heroAnim = FloatArray(4)
        val camera = FloatArray(4)
        val stats = FloatArray(4)
        val cursorState = FloatArray(4)
        val enemies = FloatArray(MAX_ENEMIES * 4)
        val enemyMeta = FloatArray(MAX_ENEMIES * 4)
        val slashes = FloatArray(MAX_SLASHES * 4)
        val slashMeta = FloatArray(MAX_SLASHES * 4)
        val sparks = FloatArray(MAX_SPARKS * 4)
    }

    private data class Enemy(
        var kind: Int = 0, // 0=dead, 1=runner, 2=brute, 3=dying
        var x: Float = 0f,
        var y: Float = FLOOR_Y,
        var dirX: Float = 1f,
        var dirY: Float = 0f,
        var speed: Float = 0.12f,
        var scale: Float = 1f,
        var hp: Int = 1,
        var phase: Float = 0f,
        var deathT: Float = 0f,
        var flash: Float = 0f,
    )

    private data class Slash(
        var active: Boolean = false,
        var x: Float = 0f,
        var y: Float = FLOOR_Y,
        var angle: Float = 0f,
        var span: Float = 1.1f,
        var radius: Float = 0.25f,
        var age: Float = 1f,
        var duration: Float = 0.22f,
        var intensity: Float = 0f,
        var style: Float = 0f,
    )

    private data class Spark(
        var active: Boolean = false,
        var x: Float = 0f,
        var y: Float = FLOOR_Y,
        var angle: Float = 0f,
        var age: Float = 1f,
        var duration: Float = 0.34f,
    )

    private val rng = Random(7331)
    private val enemies = Array(MAX_ENEMIES) { Enemy() }
    private val slashes = Array(MAX_SLASHES) { Slash() }
    private val sparks = Array(MAX_SPARKS) { Spark() }
    private val out = Uniforms()

    private var heroX = 0f
    private var heroY = FLOOR_Y
    private var facing = 0f
    private var dash = 0f
    private var swing = 0f
    private var bladeAngle = -0.35f
    private var frenzy = 0f
    private var impactFlash = 0f
    private var shake = 0f
    private var shockwave = 0f
    private var lightning = 0f
    private var lightningTimer = 6f
    private var spawnTimer = 0.8f
    private var autoSlashTimer = 0.7f
    private var prevDown = false
    private var prevCx = 0f
    private var prevCy = FLOOR_Y
    private var hasPrevCursor = false
    private var tapImpulse = 0f
    private var combo = 0f
    private var kills = 0f
    private var cpsEnergy = 0f
    private var mouseSpeed = 0f
    private var slashCursor = 0
    private var sparkCursor = 0

    init {
        spawnEnemy(-0.32f, 1)
        spawnEnemy(0.32f, 1)
    }

    fun step(rawDt: Float, aspect: Float, touchX: Float, touchY: Float, pressed: Float, inside: Float): Uniforms {
        val dt = rawDt.coerceIn(0.0001f, 0.05f)
        val safeAspect = aspect.coerceIn(0.45f, 3.8f)
        val halfSpan = (safeAspect * 0.56f).coerceAtLeast(0.28f)
        val down = pressed > 0.5f && inside > 0.5f
        val tapEdge = down && !prevDown
        prevDown = down

        val cx = (touchX - 0.5f) * safeAspect
        val cy = (touchY - 0.5f).coerceIn(-0.4f, 0.4f)
        var rawSpeed = 0f
        if (inside > 0.5f) {
            if (hasPrevCursor) {
                rawSpeed = (hypot(cx - prevCx, cy - prevCy) / dt).coerceAtMost(6f)
            }
            prevCx = cx
            prevCy = cy
            hasPrevCursor = true
        }
        val normSpeed = (rawSpeed / 1.8f).coerceIn(0f, 2f)
        mouseSpeed = mouseSpeed * exp(-dt * 7.5f) + normSpeed * (1f - exp(-dt * 7.5f))

        if (tapEdge) {
            tapImpulse = 1f
            cpsEnergy = (cpsEnergy + 0.30f).coerceAtMost(1.6f)
            frenzy = (frenzy + 0.22f).coerceAtMost(1f)
            performSlash(if (cx >= heroX) 0f else PI.toFloat(), heavy = true, halfSpan = halfSpan)
        } else {
            tapImpulse = (tapImpulse - dt * 5f).coerceAtLeast(0f)
            cpsEnergy = (cpsEnergy - dt * 0.65f).coerceAtLeast(0f)
        }

        if (rawSpeed > 0.5f) {
            frenzy = (frenzy + (rawSpeed - 0.5f) * dt * 1.1f).coerceAtMost(1f)
        } else {
            frenzy = (frenzy - dt * 0.28f).coerceAtLeast(0f)
        }

        lightningTimer -= dt
        if (lightningTimer <= 0f) {
            lightning = 0.85f + rng.nextFloat() * 0.15f
            lightningTimer = 5.5f + rng.nextFloat() * 6f
        }
        lightning = (lightning - dt * 1.8f).coerceAtLeast(0f)
        impactFlash = (impactFlash - dt * 5.2f).coerceAtLeast(0f)
        shockwave = (shockwave - dt * 2.8f).coerceAtLeast(0f)
        shake = (shake - dt * 4.5f).coerceAtLeast(0f)
        dash = (dash - dt * 3.8f).coerceAtLeast(0f)
        swing = (swing - dt * 4.2f).coerceAtLeast(0f)

        // Subtle ambient drift toward touch or center.
        val targetX = if (down) (cx * 0.45f).coerceIn(-halfSpan * 0.45f, halfSpan * 0.45f) else 0f
        heroX += (targetX - heroX) * (dt * 2.2f).coerceAtMost(1f)

        spawnTimer -= dt
        if (spawnTimer <= 0f) {
            val side = if (rng.nextBoolean()) 1f else -1f
            val brute = rng.nextFloat() < 0.22f
            spawnEnemy(side * (halfSpan + 0.08f), if (brute) 2 else 1)
            spawnTimer = (0.75f - frenzy * 0.30f).coerceAtLeast(0.32f) + rng.nextFloat() * 0.55f
        }

        var nearest: Enemy? = null
        var nearestDist = Float.MAX_VALUE
        for (e in enemies) {
            if (e.kind == 0) continue
            if (e.kind == 3) {
                e.deathT += dt * 1.45f
                if (e.deathT >= 1f) e.kind = 0
                continue
            }
            val dx = heroX - e.x
            val dist = kotlin.math.abs(dx)
            e.dirX = if (dx >= 0f) 1f else -1f
            e.phase += dt * (if (e.kind == 2) 5.5f else 9.0f)
            e.flash = (e.flash - dt * 3f).coerceAtLeast(0f)
            if (dist > 0.14f) {
                e.x += e.dirX * e.speed * dt
            }
            if (dist < nearestDist) {
                nearestDist = dist
                nearest = e
            }
        }

        autoSlashTimer -= dt
        if (nearest != null && nearestDist < 0.26f && (autoSlashTimer <= 0f || rawSpeed > 0.65f)) {
            val ang = atan2(nearest.y - heroY, nearest.x - heroX)
            performSlash(ang, heavy = frenzy > 0.45f, halfSpan = halfSpan)
            autoSlashTimer = (0.48f - frenzy * 0.22f).coerceAtLeast(0.18f)
        }

        for (s in slashes) {
            if (!s.active) continue
            s.age += dt / s.duration
            if (s.age >= 1f) s.active = false
        }
        for (sp in sparks) {
            if (!sp.active) continue
            sp.age += dt / sp.duration
            if (sp.age >= 1f) sp.active = false
        }

        return pack(cx, cy)
    }

    private fun performSlash(angle: Float, heavy: Boolean, halfSpan: Float) {
        facing = angle
        bladeAngle = angle + (if (slashCursor % 2 == 0) 0.55f else -0.55f)
        dash = 0.85f
        swing = 1.0f
        heroX = (heroX + cos(angle) * 0.045f).coerceIn(-halfSpan * 0.55f, halfSpan * 0.55f)

        val sl = slashes[slashCursor % MAX_SLASHES]
        slashCursor++
        sl.active = true
        sl.x = heroX
        sl.y = heroY + 0.03f
        sl.angle = angle
        sl.span = if (heavy) 1.32f else 1.05f
        sl.radius = if (heavy) 0.27f else 0.23f
        sl.age = 0f
        sl.duration = if (heavy) 0.26f else 0.20f
        sl.intensity = if (heavy) 1.15f else 0.92f
        sl.style = if (heavy) 1f else 0f

        var hitAny = false
        for (e in enemies) {
            if (e.kind != 1 && e.kind != 2) continue
            val dx = e.x - heroX
            val dy = e.y - heroY
            val dist = hypot(dx, dy)
            if (dist < sl.radius + 0.09f) {
                e.hp -= if (heavy) 2 else 1
                e.flash = 1f
                hitAny = true
                spawnSpark(e.x, e.y + 0.02f, atan2(dy, dx))
                if (e.hp <= 0) {
                    e.kind = 3
                    e.deathT = 0f
                    e.dirX = cos(angle)
                    e.dirY = sin(angle) * 0.4f + 0.35f
                    kills += 1f
                    combo += 1f
                }
            }
        }
        if (hitAny) {
            impactFlash = if (heavy) 0.65f else 0.38f
            shockwave = if (heavy) 0.72f else 0.35f
            shake = if (heavy) 0.012f else 0.006f
        }
    }

    private fun spawnEnemy(x: Float, kind: Int) {
        val slot = enemies.firstOrNull { it.kind == 0 } ?: return
        slot.kind = kind
        slot.x = x
        slot.y = FLOOR_Y
        slot.dirX = if (x > heroX) -1f else 1f
        slot.dirY = 0f
        slot.speed = if (kind == 2) 0.085f else (0.14f + rng.nextFloat() * 0.05f)
        slot.scale = if (kind == 2) 1.18f else 0.96f
        slot.hp = if (kind == 2) 2 else 1
        slot.phase = rng.nextFloat() * 6.28f
        slot.deathT = 0f
        slot.flash = 0f
    }

    private fun spawnSpark(x: Float, y: Float, angle: Float) {
        val sp = sparks[sparkCursor % MAX_SPARKS]
        sparkCursor++
        sp.active = true
        sp.x = x
        sp.y = y
        sp.angle = angle
        sp.age = 0f
        sp.duration = 0.30f + rng.nextFloat() * 0.14f
    }

    private fun pack(cx: Float, cy: Float): Uniforms {
        out.hero[0] = heroX; out.hero[1] = heroY; out.hero[2] = facing; out.hero[3] = dash
        out.heroAnim[0] = swing; out.heroAnim[1] = bladeAngle; out.heroAnim[2] = frenzy; out.heroAnim[3] = impactFlash
        val sx = if (shake > 0.001f) (rng.nextFloat() - 0.5f) * shake else 0f
        val sy = if (shake > 0.001f) (rng.nextFloat() - 0.5f) * shake else 0f
        out.camera[0] = sx; out.camera[1] = sy; out.camera[2] = shockwave; out.camera[3] = lightning
        out.stats[0] = kills; out.stats[1] = combo; out.stats[2] = cpsEnergy; out.stats[3] = mouseSpeed
        out.cursorState[0] = cx; out.cursorState[1] = cy; out.cursorState[2] = tapImpulse; out.cursorState[3] = facing

        for (i in 0 until MAX_ENEMIES) {
            val e = enemies[i]
            val o = i * 4
            out.enemies[o] = e.x
            out.enemies[o + 1] = e.y
            out.enemies[o + 2] = e.kind.toFloat()
            out.enemies[o + 3] = if (e.kind == 3) e.deathT else e.phase
            out.enemyMeta[o] = e.dirX
            out.enemyMeta[o + 1] = e.dirY
            out.enemyMeta[o + 2] = e.scale
            out.enemyMeta[o + 3] = e.flash
        }
        for (j in 0 until MAX_SLASHES) {
            val s = slashes[j]
            val o = j * 4
            out.slashes[o] = s.x
            out.slashes[o + 1] = s.y
            out.slashes[o + 2] = s.angle
            out.slashes[o + 3] = if (s.active) s.age else 1.0f
            out.slashMeta[o] = s.span
            out.slashMeta[o + 1] = s.radius
            out.slashMeta[o + 2] = s.intensity
            out.slashMeta[o + 3] = s.style
        }
        for (k in 0 until MAX_SPARKS) {
            val sp = sparks[k]
            val o = k * 4
            out.sparks[o] = sp.x
            out.sparks[o + 1] = sp.y
            out.sparks[o + 2] = sp.angle
            out.sparks[o + 3] = if (sp.active) sp.age else 1.0f
        }
        return out
    }
}
