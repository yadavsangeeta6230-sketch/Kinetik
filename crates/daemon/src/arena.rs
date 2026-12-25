use std::f32::consts::{PI, TAU};

use bytemuck::{Pod, Zeroable};

pub const MAX_ENEMIES: usize = 16;
pub const MAX_SLASHES: usize = 8;
pub const MAX_SPARKS: usize = 12;

/// Fixed 16-byte-aligned uniform layout matching `cbuffer M7Arena : register(b1)`
/// byte-for-byte across DXC (`-fvk-use-dx-layout`), SPIR-V, and D3DCompile FXC.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct ArenaUniforms {
    /// xy = hero arena pos, z = facing angle (rad), w = dash/pose intensity (0..1+)
    pub hero: [f32; 4],
    /// x = swing_phase (0..1), y = blade world angle (rad), z = frenzy (0..1), w = impact flash (0..1)
    pub hero_anim: [f32; 4],
    /// xy = camera shake offset, z = shockwave intensity (0..1), w = lightning flash (0..1)
    pub camera: [f32; 4],
    /// x = kills, y = combo, z = cps_energy (0..1+), w = normalized mouse speed (0..1+)
    pub stats: [f32; 4],
    /// xy = cursor arena pos, z = tap_impulse (0..1), w = aim angle (rad)
    pub cursor_state: [f32; 4],
    /// xy = pos, z = kind (0=empty, 1=runner, 2=brute, 3=dying, 4=spearman), w = anim phase or death_t (0..1)
    pub enemies: [[f32; 4]; MAX_ENEMIES],
    /// xy = facing/slice dir, z = scale, w = hit_flash / telegraph (0..1)
    pub enemy_meta: [[f32; 4]; MAX_ENEMIES],
    /// xy = origin, z = center angle (rad), w = age (0..1; >=1 inactive)
    pub slashes: [[f32; 4]; MAX_SLASHES],
    /// x = arc half-span (rad), y = radius, z = intensity, w = style (0=normal, 1=heavy/multi, 2=parry)
    pub slash_meta: [[f32; 4]; MAX_SLASHES],
    /// xy = origin, z = dir angle (rad), w = age (0..1; >=1 inactive)
    pub sparks: [[f32; 4]; MAX_SPARKS],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EnemyState {
    Dead,
    Runner,
    Brute,
    Dying,
    Spearman,
}

impl EnemyState {
    fn is_alive(self) -> bool {
        matches!(self, Self::Runner | Self::Brute | Self::Spearman)
    }
}

#[derive(Clone, Copy, Debug)]
struct Enemy {
    state: EnemyState,
    x: f32,
    y: f32,
    dir_x: f32,
    dir_y: f32,
    speed: f32,
    scale: f32,
    hp: u8,
    phase: f32,
    death_t: f32,
    flash: f32,
}

impl Default for Enemy {
    fn default() -> Self {
        Self {
            state: EnemyState::Dead,
            x: 0.0,
            y: 0.0,
            dir_x: 1.0,
            dir_y: 0.0,
            speed: 0.12,
            scale: 1.0,
            hp: 1,
            phase: 0.0,
            death_t: 0.0,
            flash: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Slash {
    active: bool,
    x: f32,
    y: f32,
    angle: f32,
    span: f32,
    radius: f32,
    age: f32,
    duration: f32,
    intensity: f32,
    style: f32,
}

impl Default for Slash {
    fn default() -> Self {
        Self {
            active: false,
            x: 0.0,
            y: 0.0,
            angle: 0.0,
            span: 1.1,
            radius: 0.25,
            age: 1.0,
            duration: 0.22,
            intensity: 0.0,
            style: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Spark {
    active: bool,
    x: f32,
    y: f32,
    angle: f32,
    age: f32,
    duration: f32,
}

impl Default for Spark {
    fn default() -> Self {
        Self {
            active: false,
            x: 0.0,
            y: 0.0,
            angle: 0.0,
            age: 1.0,
            duration: 0.45,
        }
    }
}

/// Deterministic lightweight RNG (no external crate required).
#[derive(Clone, Copy, Debug)]
struct Rng(u32);

impl Rng {
    fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = if x == 0 { 0xA3C5_9AC3 } else { x };
        self.0
    }

    fn f32(&mut self) -> f32 {
        (self.next_u32() as f32) / (u32::MAX as f32)
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f32()
    }
}

pub struct Arena {
    rng: Rng,
    hero_x: f32,
    hero_y: f32,
    hero_vx: f32,
    hero_vy: f32,
    facing: f32,
    blade_angle: f32,
    swing_phase: f32,
    swing_dir: f32,
    slash_cooldown: f32,
    dash_pose: f32,
    frenzy: f32,
    hitstop: f32,
    impact_flash: f32,
    shake_mag: f32,
    shake_x: f32,
    shake_y: f32,
    shockwave: f32,
    lightning: f32,
    lightning_timer: f32,
    kills: u32,
    combo: u32,
    combo_timer: f32,
    cps_energy: f32,
    mouse_speed: f32,
    tap_impulse: f32,
    prev_cursor: Option<(f32, f32)>,
    prev_down: bool,
    idle_time: f32,
    spawn_timer: f32,
    slash_cursor: usize,
    spark_cursor: usize,
    enemies: [Enemy; MAX_ENEMIES],
    slashes: [Slash; MAX_SLASHES],
    sparks: [Spark; MAX_SPARKS],
    sim_time: f32,
}

impl Default for Arena {
    fn default() -> Self {
        Self::new()
    }
}

fn wrap_angle(mut a: f32) -> f32 {
    while a > PI {
        a -= TAU;
    }
    while a < -PI {
        a += TAU;
    }
    a
}

fn angle_diff(a: f32, b: f32) -> f32 {
    wrap_angle(a - b).abs()
}

fn screen_uv_to_arena(u: f32, v: f32, aspect: f32) -> (f32, f32) {
    ((u - 0.5) * aspect, 0.5 - v)
}

impl Arena {
    const HOME_Y: f32 = -0.10;

    pub fn new() -> Self {
        let mut arena = Self {
            rng: Rng(0x5EED_CAFE),
            hero_x: 0.0,
            hero_y: Self::HOME_Y,
            hero_vx: 0.0,
            hero_vy: 0.0,
            facing: 0.0,
            blade_angle: -0.45,
            swing_phase: 0.0,
            swing_dir: 1.0,
            slash_cooldown: 0.0,
            dash_pose: 0.0,
            frenzy: 0.0,
            hitstop: 0.0,
            impact_flash: 0.0,
            shake_mag: 0.0,
            shake_x: 0.0,
            shake_y: 0.0,
            shockwave: 0.0,
            lightning: 0.0,
            lightning_timer: 4.5,
            kills: 0,
            combo: 0,
            combo_timer: 0.0,
            cps_energy: 0.0,
            mouse_speed: 0.0,
            tap_impulse: 0.0,
            prev_cursor: None,
            prev_down: false,
            idle_time: 0.0,
            spawn_timer: 0.25,
            slash_cursor: 0,
            spark_cursor: 0,
            enemies: [Enemy::default(); MAX_ENEMIES],
            slashes: [Slash::default(); MAX_SLASHES],
            sparks: [Spark::default(); MAX_SPARKS],
            sim_time: 0.0,
        };
        // Seed a balanced trio of approaching archetypes so frame 0 looks cinematic.
        let initial_kinds = [
            EnemyState::Runner,
            EnemyState::Spearman,
            EnemyState::Brute,
            EnemyState::Runner,
            EnemyState::Spearman,
        ];
        for (i, kind) in initial_kinds.into_iter().enumerate() {
            let angle = i as f32 * (TAU / 5.0) + 0.3;
            arena.spawn_enemy_at_angle(angle, 1.7777, kind, 0.50 + (i % 2) as f32 * 0.08);
        }
        arena
    }

    /// Rich mid-battle snapshot used for crisp Library shader thumbnails.
    pub fn demo_uniforms() -> ArenaUniforms {
        let mut arena = Self::new();
        arena.hero_x = -0.04;
        arena.hero_y = -0.09;
        arena.facing = 0.22;
        arena.blade_angle = 0.65;
        arena.dash_pose = 0.92;
        arena.swing_phase = 0.68;
        arena.frenzy = 0.85;
        arena.impact_flash = 0.48;
        arena.shockwave = 0.62;
        arena.lightning = 0.55;
        arena.kills = 47;
        arena.combo = 12;
        arena.cps_energy = 0.82;
        arena.mouse_speed = 0.78;
        arena.enemies = [Enemy::default(); MAX_ENEMIES];

        let placements: &[(f32, f32, EnemyState, f32, f32)] = &[
            (0.28, -0.02, EnemyState::Dying, 1.04, 0.22),
            (0.22, -0.18, EnemyState::Dying, 1.20, 0.36),
            (-0.44, -0.04, EnemyState::Brute, 1.30, 0.3),
            (-0.31, 0.14, EnemyState::Spearman, 1.08, 1.1),
            (0.45, 0.10, EnemyState::Spearman, 1.10, 2.0),
            (0.56, -0.16, EnemyState::Brute, 1.32, 3.1),
            (-0.56, -0.24, EnemyState::Runner, 1.02, 0.6),
            (-0.18, 0.21, EnemyState::Runner, 0.92, 1.7),
            (0.14, 0.20, EnemyState::Runner, 0.94, 2.6),
            (-0.24, -0.32, EnemyState::Spearman, 1.08, 0.2),
            (0.38, -0.30, EnemyState::Runner, 1.06, 1.4),
        ];
        for (i, &(x, y, state, scale, phase)) in placements.iter().enumerate() {
            let dx = arena.hero_x - x;
            let dy = arena.hero_y - y;
            let len = (dx * dx + dy * dy).sqrt().max(1e-4);
            arena.enemies[i] = Enemy {
                state,
                x,
                y,
                dir_x: if state == EnemyState::Dying {
                    0.82
                } else {
                    dx / len
                },
                dir_y: if state == EnemyState::Dying {
                    0.57
                } else {
                    dy / len
                },
                speed: 0.14,
                scale,
                hp: 1,
                phase,
                death_t: if state == EnemyState::Dying {
                    phase
                } else {
                    0.0
                },
                flash: if state == EnemyState::Dying {
                    0.85
                } else {
                    0.18
                },
            };
        }
        arena.slashes[0] = Slash {
            active: true,
            x: 0.04,
            y: -0.08,
            angle: 0.12,
            span: 1.55,
            radius: 0.34,
            age: 0.22,
            duration: 0.26,
            intensity: 1.0,
            style: 1.0,
        };
        arena.slashes[1] = Slash {
            active: true,
            x: -0.08,
            y: -0.10,
            angle: 2.65,
            span: 1.25,
            radius: 0.27,
            age: 0.48,
            duration: 0.24,
            intensity: 0.72,
            style: 0.0,
        };
        arena.sparks[0] = Spark {
            active: true,
            x: 0.26,
            y: -0.03,
            angle: 0.28,
            age: 0.20,
            duration: 0.45,
        };
        arena.sparks[1] = Spark {
            active: true,
            x: 0.20,
            y: -0.16,
            angle: -0.45,
            age: 0.34,
            duration: 0.45,
        };
        arena.pack()
    }

    /// Advance the persistent arena simulation by `dt` seconds.
    /// `mouse` is `[u, v, left_button_down, cursor_inside]`.
    pub fn step(&mut self, raw_dt: f32, aspect: f32, mouse: [f32; 4]) -> ArenaUniforms {
        let dt = raw_dt.clamp(0.0001, 0.05);
        let aspect = aspect.clamp(0.6, 3.8);
        self.sim_time += dt;

        let inside = mouse[3] > 0.5;
        let down = mouse[2] > 0.5;
        let tap_edge = down && !self.prev_down;
        self.prev_down = down;

        let (cx, cy) = if inside {
            screen_uv_to_arena(mouse[0], mouse[1], aspect)
        } else {
            self.prev_cursor.unwrap_or((self.hero_x + 0.2, self.hero_y))
        };

        let mut raw_speed = 0.0f32;
        if inside {
            if let Some((px, py)) = self.prev_cursor {
                let dist = ((cx - px).powi(2) + (cy - py).powi(2)).sqrt();
                raw_speed = (dist / dt).min(6.0);
            }
            self.prev_cursor = Some((cx, cy));
        }

        // Smooth mouse speed & idle detection.
        let norm_speed = (raw_speed / 1.8).clamp(0.0, 2.0);
        self.mouse_speed =
            self.mouse_speed * (-dt * 7.5).exp() + norm_speed * (1.0 - (-dt * 7.5).exp());
        if tap_edge || raw_speed > 0.08 {
            self.idle_time = 0.0;
        } else {
            self.idle_time = (self.idle_time + dt).min(60.0);
        }

        // Rising-edge clicks and rapid swipes pump attack frenzy & CPS energy.
        if tap_edge {
            self.tap_impulse = 1.0;
            self.cps_energy = (self.cps_energy + 0.28).min(1.6);
            self.frenzy = (self.frenzy + 0.18).min(1.0);
        } else {
            self.tap_impulse = (self.tap_impulse - dt * 5.0).max(0.0);
            self.cps_energy = (self.cps_energy - dt * 0.65).max(0.0);
        }
        if raw_speed > 0.45 {
            self.frenzy = (self.frenzy + (raw_speed - 0.45) * dt * 1.15).min(1.0);
        } else {
            self.frenzy = (self.frenzy - dt * 0.30).max(0.0);
        }

        // Hitstop briefly dilates enemy/motion time for visceral katana impact feel.
        let world_dt = if self.hitstop > 0.0 {
            self.hitstop = (self.hitstop - dt).max(0.0);
            dt * 0.18
        } else {
            dt
        };

        // Lightning storm flashes (ambient + subtle burst on high combos).
        self.lightning_timer -= dt;
        if self.lightning_timer <= 0.0 {
            self.lightning = 0.85 + self.rng.f32() * 0.15;
            self.lightning_timer = self.rng.range(5.5, 11.5);
        } else {
            self.lightning = (self.lightning - dt * 2.8).max(0.0);
        }

        // Update decay timers.
        self.slash_cooldown = (self.slash_cooldown - dt).max(0.0);
        self.swing_phase = (self.swing_phase - dt * 3.8).max(0.0);
        self.dash_pose = (self.dash_pose - dt * 3.2).max(0.0);
        self.impact_flash = (self.impact_flash - dt * 4.5).max(0.0);
        self.shockwave = (self.shockwave - dt * 2.6).max(0.0);
        if self.combo_timer > 0.0 {
            self.combo_timer -= dt;
            if self.combo_timer <= 0.0 {
                self.combo = 0;
            }
        }
        self.shake_mag = (self.shake_mag - dt * 0.14).max(0.0);
        if self.shake_mag > 0.0002 {
            self.shake_x = self.rng.range(-self.shake_mag, self.shake_mag);
            self.shake_y = self.rng.range(-self.shake_mag, self.shake_mag);
        } else {
            self.shake_x = 0.0;
            self.shake_y = 0.0;
        }

        // Facing follows the cursor (or nearest threat when idle).
        let nearest_threat = self.nearest_alive_enemy();
        let aim_angle = if inside && self.idle_time < 3.0 {
            let dx = cx - self.hero_x;
            let dy = cy - self.hero_y;
            if dx * dx + dy * dy > 0.0004 {
                dy.atan2(dx)
            } else {
                self.facing
            }
        } else if let Some((_, ex, ey, _)) = nearest_threat {
            (ey - self.hero_y).atan2(ex - self.hero_x)
        } else {
            self.facing
        };
        self.facing =
            wrap_angle(self.facing + wrap_angle(aim_angle - self.facing) * (dt * 14.0).min(1.0));

        // Player slash triggers:
        // 1. Rapid taps (left-click rising edge)
        // 2. Fast mouse sweeps (velocity > threshold)
        // 3. Holding left button while moving
        // 4. Subtle idle auto-parry so the wallpaper stays alive when unattended
        let min_cd = (0.14 - self.frenzy * 0.085 - (self.cps_energy.min(1.0) * 0.025)).max(0.048);
        let fast_swipe = inside && raw_speed > 0.62 && self.slash_cooldown <= 0.0;
        let hold_slash = inside && down && self.slash_cooldown <= 0.0;
        let tap_slash = tap_edge && self.slash_cooldown <= 0.04;
        if tap_slash || fast_swipe || hold_slash {
            let style = if self.frenzy > 0.65 || tap_edge {
                1.0
            } else {
                0.0
            };
            self.execute_slash(aim_angle, style, true);
            self.slash_cooldown = if tap_edge { min_cd * 0.72 } else { min_cd };
        } else if self.idle_time > 3.2
            && self.slash_cooldown <= 0.0
            && let Some((_, ex, ey, dist)) = nearest_threat
            && dist < 0.245
        {
            self.execute_slash((ey - self.hero_y).atan2(ex - self.hero_x), 2.0, false);
            self.slash_cooldown = 0.42;
        }

        // Hero velocity + spring tether around center so framing stays heroic.
        let home_dx = -self.hero_x;
        let home_dy = Self::HOME_Y - self.hero_y;
        self.hero_vx += home_dx * dt * 8.5;
        self.hero_vy += home_dy * dt * 8.5;
        let drag = (-dt * 8.0).exp();
        self.hero_vx *= drag;
        self.hero_vy *= drag;
        self.hero_x = (self.hero_x + self.hero_vx * world_dt).clamp(-0.32 * aspect, 0.32 * aspect);
        self.hero_y = (self.hero_y + self.hero_vy * world_dt).clamp(-0.32, 0.10);

        // Update slashes & sparks.
        for slash in &mut self.slashes {
            if slash.active {
                slash.age += dt / slash.duration.max(0.05);
                if slash.age >= 1.0 {
                    slash.active = false;
                    slash.age = 1.0;
                }
            }
        }
        for spark in &mut self.sparks {
            if spark.active {
                spark.age += dt / spark.duration.max(0.08);
                if spark.age >= 1.0 {
                    spark.active = false;
                    spark.age = 1.0;
                }
            }
        }

        // Spawn 360-degree enemy waves; intensity scales smoothly with frenzy & combo.
        let alive = self
            .enemies
            .iter()
            .filter(|e| e.state.is_alive())
            .count();
        let target_alive = (6 + (self.frenzy * 6.0) as usize + (self.combo / 8) as usize).min(13);
        self.spawn_timer -= world_dt;
        if self.spawn_timer <= 0.0 && alive < target_alive {
            let roll = self.rng.f32();
            let brute_chance = 0.18 + self.frenzy * 0.12;
            let spear_chance = 0.28 + self.frenzy * 0.04;
            let kind = if roll < brute_chance {
                EnemyState::Brute
            } else if roll < brute_chance + spear_chance {
                EnemyState::Spearman
            } else {
                EnemyState::Runner
            };
            let angle = self.rng.range(0.0, TAU);
            let radius = self.rng.range(0.58, 0.72);
            self.spawn_enemy_at_angle(angle, aspect, kind, radius);
            let base_interval = 0.78 - self.frenzy * 0.44 - (self.combo as f32 * 0.008).min(0.2);
            self.spawn_timer = base_interval.clamp(0.16, 0.90);
        }

        // Update enemy movement & dying dissolve timers.
        for enemy in &mut self.enemies {
            match enemy.state {
                EnemyState::Dead => {}
                EnemyState::Dying => {
                    enemy.death_t += dt * 1.65;
                    enemy.x += enemy.dir_x * dt * 0.14;
                    enemy.y += enemy.dir_y * dt * 0.14;
                    enemy.flash = (enemy.flash - dt * 2.5).max(0.0);
                    if enemy.death_t >= 1.0 {
                        enemy.state = EnemyState::Dead;
                        enemy.death_t = 1.0;
                    }
                }
                EnemyState::Runner | EnemyState::Brute | EnemyState::Spearman => {
                    let cadence = match enemy.state {
                        EnemyState::Brute => 5.0,
                        EnemyState::Spearman => 7.4,
                        _ => 10.2,
                    };
                    enemy.phase += world_dt * cadence;
                    enemy.flash = (enemy.flash - dt * 5.0).max(0.0);
                    let dx = self.hero_x - enemy.x;
                    let dy = self.hero_y - enemy.y;
                    let dist = (dx * dx + dy * dy).sqrt().max(1e-4);
                    enemy.dir_x = dx / dist;
                    enemy.dir_y = dy / dist;
                    let keep_out = match enemy.state {
                        EnemyState::Brute => 0.215,
                        EnemyState::Spearman => 0.245,
                        _ => 0.175,
                    };
                    if dist > keep_out {
                        let speed_boost = 1.0 + self.frenzy * 0.42;
                        enemy.x += enemy.dir_x * enemy.speed * speed_boost * world_dt;
                        enemy.y += enemy.dir_y * enemy.speed * speed_boost * world_dt;
                    } else {
                        // Gentle circling/telegraph pulse near the samurai.
                        enemy.x += -enemy.dir_y * enemy.speed * 0.45 * world_dt;
                        enemy.y += enemy.dir_x * enemy.speed * 0.45 * world_dt;
                        enemy.flash = enemy.flash.max((self.sim_time * 8.0).sin() * 0.5 + 0.5);
                    }
                }
            }
        }

        // Keep alive enemies cleanly separated so 360° waves never clump into a blob.
        for i in 0..MAX_ENEMIES {
            if !self.enemies[i].state.is_alive() {
                continue;
            }
            for j in (i + 1)..MAX_ENEMIES {
                if !self.enemies[j].state.is_alive() {
                    continue;
                }
                let dx = self.enemies[i].x - self.enemies[j].x;
                let dy = self.enemies[i].y - self.enemies[j].y;
                let d2 = dx * dx + dy * dy;
                let min_d = 0.165;
                if d2 < min_d * min_d {
                    let d = d2.sqrt().max(1e-4);
                    let push = (min_d - d) * 0.5 * (world_dt * 12.0).min(1.0);
                    let nx = dx / d;
                    let ny = dy / d;
                    self.enemies[i].x += nx * push;
                    self.enemies[i].y += ny * push;
                    self.enemies[j].x -= nx * push;
                    self.enemies[j].y -= ny * push;
                }
            }
        }

        self.pack()
    }

    fn nearest_alive_enemy(&self) -> Option<(usize, f32, f32, f32)> {
        let mut best: Option<(usize, f32, f32, f32)> = None;
        for (i, e) in self.enemies.iter().enumerate() {
            if !e.state.is_alive() {
                continue;
            }
            let d = ((e.x - self.hero_x).powi(2) + (e.y - self.hero_y).powi(2)).sqrt();
            if best.is_none_or(|(_, _, _, bd)| d < bd) {
                best = Some((i, e.x, e.y, d));
            }
        }
        best
    }

    fn spawn_enemy_at_angle(
        &mut self,
        angle: f32,
        aspect: f32,
        kind: EnemyState,
        radius: f32,
    ) {
        let Some(slot) = self
            .enemies
            .iter_mut()
            .find(|e| e.state == EnemyState::Dead)
        else {
            return;
        };
        let rx = radius * aspect.max(1.0) * 0.62;
        let ry = radius * 0.56;
        // Clamp upper Y slightly below the moon sky so enemies emerge from the rooftop mist.
        let x = angle.cos() * rx;
        let y = (Self::HOME_Y + angle.sin() * ry).clamp(-0.48, 0.19);
        let dx = self.hero_x - x;
        let dy = self.hero_y - y;
        let len = (dx * dx + dy * dy).sqrt().max(1e-4);
        let (speed, scale, hp) = match kind {
            EnemyState::Brute => (
                self.rng.range(0.080, 0.112),
                self.rng.range(1.22, 1.38),
                2,
            ),
            EnemyState::Spearman => (
                self.rng.range(0.115, 0.155),
                self.rng.range(1.00, 1.14),
                1,
            ),
            _ => (
                self.rng.range(0.150, 0.220),
                self.rng.range(0.90, 1.05),
                1,
            ),
        };
        *slot = Enemy {
            state: kind,
            x,
            y,
            dir_x: dx / len,
            dir_y: dy / len,
            speed,
            scale,
            hp,
            phase: self.rng.range(0.0, TAU),
            death_t: 0.0,
            flash: 0.0,
        };
    }

    fn execute_slash(&mut self, aim_angle: f32, style: f32, lunge: bool) {
        self.swing_dir = -self.swing_dir;
        self.swing_phase = 1.0;
        self.dash_pose = 1.0;
        self.blade_angle = wrap_angle(aim_angle + self.swing_dir * 0.85);
        self.facing = aim_angle;

        let dir_x = aim_angle.cos();
        let dir_y = aim_angle.sin();
        if lunge {
            let lunge_power = 0.55 + self.frenzy * 0.65;
            self.hero_vx += dir_x * lunge_power;
            self.hero_vy += dir_y * lunge_power;
        }

        let span = 1.05 + self.frenzy * 0.72; // 60°..101° half-span (120°..202° full arc)
        let radius = 0.26 + self.frenzy * 0.14;
        let origin_x = self.hero_x + dir_x * 0.03;
        let origin_y = self.hero_y + dir_y * 0.03;

        let slash_idx = self.slash_cursor;
        self.slash_cursor = (self.slash_cursor + 1) % MAX_SLASHES;
        self.slashes[slash_idx] = Slash {
            active: true,
            x: origin_x,
            y: origin_y,
            angle: aim_angle,
            span,
            radius,
            age: 0.0,
            duration: (0.24 - self.frenzy * 0.05).max(0.14),
            intensity: 0.85 + self.frenzy * 0.35,
            style,
        };

        let mut kills_this_swing = 0u32;
        let mut hit_brute = false;
        let damage = if self.frenzy >= 0.55 || style >= 1.0 {
            2
        } else {
            1
        };
        let mut spark_points = Vec::with_capacity(6);
        for enemy in &mut self.enemies {
            if !enemy.state.is_alive() {
                continue;
            }
            let dx = enemy.x - origin_x;
            let dy = enemy.y - origin_y;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > radius + 0.055 * enemy.scale {
                continue;
            }
            let enemy_angle = dy.atan2(dx);
            if dist > 0.07 && angle_diff(enemy_angle, aim_angle) > span + 0.16 {
                continue;
            }
            spark_points.push((enemy.x, enemy.y, enemy_angle));
            enemy.flash = 1.0;
            if enemy.hp <= damage {
                hit_brute |= enemy.state == EnemyState::Brute;
                enemy.state = EnemyState::Dying;
                enemy.death_t = 0.0;
                enemy.dir_x = dir_x;
                enemy.dir_y = dir_y;
                kills_this_swing += 1;
            } else {
                enemy.hp = enemy.hp.saturating_sub(damage);
                enemy.x += dir_x * 0.055;
                enemy.y += dir_y * 0.055;
            }
        }
        for (sx, sy, sa) in spark_points {
            self.push_spark(sx, sy, sa);
        }

        if kills_this_swing > 0 {
            self.kills = self.kills.saturating_add(kills_this_swing);
            self.combo = self.combo.saturating_add(kills_this_swing);
            self.combo_timer = 2.6;
            self.impact_flash =
                (self.impact_flash + 0.35 + kills_this_swing as f32 * 0.16).min(1.0);
            self.shake_mag = (self.shake_mag + 0.008 + kills_this_swing as f32 * 0.005).min(0.026);
            if kills_this_swing >= 2 || hit_brute {
                self.hitstop = 0.034;
                self.shockwave = 1.0;
            } else if self.combo.is_multiple_of(10) {
                self.shockwave = 0.9;
                self.lightning = self.lightning.max(0.75);
            }
        }
    }

    fn push_spark(&mut self, x: f32, y: f32, angle: f32) {
        let idx = self.spark_cursor;
        self.spark_cursor = (self.spark_cursor + 1) % MAX_SPARKS;
        self.sparks[idx] = Spark {
            active: true,
            x,
            y,
            angle,
            age: 0.0,
            duration: 0.38,
        };
    }

    pub fn pack(&self) -> ArenaUniforms {
        let mut enemies = [[0.0f32; 4]; MAX_ENEMIES];
        let mut enemy_meta = [[0.0f32; 4]; MAX_ENEMIES];
        for (i, e) in self.enemies.iter().enumerate() {
            let kind = match e.state {
                EnemyState::Dead => 0.0,
                EnemyState::Runner => 1.0,
                EnemyState::Brute => 2.0,
                EnemyState::Dying => 3.0,
                EnemyState::Spearman => 4.0,
            };
            let phase_or_death = if e.state == EnemyState::Dying {
                e.death_t
            } else {
                e.phase
            };
            enemies[i] = [e.x, e.y, kind, phase_or_death];
            enemy_meta[i] = [e.dir_x, e.dir_y, e.scale, e.flash];
        }

        let mut slashes = [[0.0f32; 4]; MAX_SLASHES];
        let mut slash_meta = [[0.0f32; 4]; MAX_SLASHES];
        for (i, s) in self.slashes.iter().enumerate() {
            slashes[i] = if s.active {
                [s.x, s.y, s.angle, s.age]
            } else {
                [0.0, 0.0, 0.0, 2.0]
            };
            slash_meta[i] = [s.span, s.radius, s.intensity, s.style];
        }

        let mut sparks = [[0.0f32; 4]; MAX_SPARKS];
        for (i, sp) in self.sparks.iter().enumerate() {
            sparks[i] = if sp.active {
                [sp.x, sp.y, sp.angle, sp.age]
            } else {
                [0.0, 0.0, 0.0, 2.0]
            };
        }

        let (cx, cy) = self.prev_cursor.unwrap_or((self.hero_x, self.hero_y));
        ArenaUniforms {
            hero: [self.hero_x, self.hero_y, self.facing, self.dash_pose],
            hero_anim: [
                self.swing_phase,
                self.blade_angle,
                self.frenzy,
                self.impact_flash,
            ],
            camera: [self.shake_x, self.shake_y, self.shockwave, self.lightning],
            stats: [
                self.kills as f32,
                self.combo as f32,
                self.cps_energy,
                self.mouse_speed,
            ],
            cursor_state: [cx, cy, self.tap_impulse, self.facing],
            enemies,
            enemy_meta,
            slashes,
            slash_meta,
            sparks,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arena_uniforms_matches_hlsl_b1_byte_size() {
        assert_eq!(
            std::mem::size_of::<ArenaUniforms>(),
            kinetikwall_shared::shaders::ARENA_BUFFER_BYTES
        );
    }

    #[test]
    fn rapid_tap_and_mouse_speed_kill_nearby_enemies_persistently() {
        let mut arena = Arena::new();
        // Place a runner directly to the right of the hero within slash range.
        arena.enemies[0] = Enemy {
            state: EnemyState::Runner,
            x: 0.16,
            y: Arena::HOME_Y,
            dir_x: -1.0,
            dir_y: 0.0,
            speed: 0.05,
            scale: 1.0,
            hp: 1,
            phase: 0.0,
            death_t: 0.0,
            flash: 0.0,
        };
        for i in 1..MAX_ENEMIES {
            arena.enemies[i] = Enemy::default();
        }
        // Trigger a left-click rising edge aimed right (u = 0.65, v = 0.60).
        let packed = arena.step(0.016, 16.0 / 9.0, [0.65, 0.60, 1.0, 1.0]);
        assert_eq!(packed.stats[0] as u32, 1, "kill count should increment");
        assert_eq!(packed.stats[1] as u32, 1, "combo should increment");
        assert_eq!(packed.enemies[0][2], 3.0, "enemy should enter dying state");
        assert!(packed.slashes[0][3] < 1.0, "slash arc should be active");

        // Releasing mouse button must NOT resurrect the killed enemy.
        let after = arena.step(0.016, 16.0 / 9.0, [0.65, 0.60, 0.0, 1.0]);
        assert_eq!(after.stats[0] as u32, 1);
        assert_eq!(after.enemies[0][2], 3.0);
    }

    #[test]
    fn fast_mouse_swipe_triggers_frenzy_and_slash() {
        let mut arena = Arena::new();
        arena.step(0.016, 16.0 / 9.0, [0.40, 0.60, 0.0, 1.0]);
        let packed = arena.step(0.016, 16.0 / 9.0, [0.75, 0.55, 0.0, 1.0]);
        assert!(packed.hero_anim[2] > 0.05, "fast swipe should build frenzy");
        assert!(packed.stats[3] > 0.2, "mouse speed metric should increase");
        assert!(
            packed.slashes.iter().any(|s| s[3] < 1.0),
            "fast swipe should trigger a slash arc"
        );
    }

    #[test]
    fn spearman_packs_as_kind_four_and_can_be_slain() {
        let mut arena = Arena::new();
        arena.enemies = [Enemy::default(); MAX_ENEMIES];
        arena.enemies[0] = Enemy {
            state: EnemyState::Spearman,
            x: 0.19,
            y: Arena::HOME_Y,
            dir_x: -1.0,
            dir_y: 0.0,
            speed: 0.13,
            scale: 1.06,
            hp: 1,
            phase: 0.5,
            death_t: 0.0,
            flash: 0.0,
        };
        let idle = arena.pack();
        assert_eq!(idle.enemies[0][2], 4.0, "spearman must pack as kind 4.0");
        let after = arena.step(0.016, 16.0 / 9.0, [0.68, 0.60, 1.0, 1.0]);
        assert_eq!(after.enemies[0][2], 3.0, "spearman enters dying state on slash");
    }
}
