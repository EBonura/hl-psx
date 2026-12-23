//! Dynamic point lights and the studio-model light point, as pure rules the host test
//! runner can check: a small fixed table of lights (the engine's dlights: a muzzle flash,
//! an explosion's flash and glow, a TE_DLIGHT), what one adds to a world vertex colour or
//! to an actor's light, and the light under a point read from the floor's vertex light
//! (R_LightPoint) with the direction its gradient gives (R_StudioDynamicLight).
//!
//! Units: world units for positions and radii, the radius kept in sixteenths so a decay
//! per 20 Hz tick stays exact; light added in the lightmap's 0..255 scale, the way
//! R_AddDynamicLights adds `(rad - dist) * colour` beside the lightmap's own samples.

/// Lights alive at once (the engine keeps 32; a firefight here needs a handful).
pub const SLOTS: usize = 6;

/// One dynamic light.
#[derive(Clone, Copy, Default)]
pub struct DLight {
    pub pos: [i32; 3],
    /// Radius in sixteenths of a unit; 0 = free.
    pub radius16: i32,
    /// Radius lost per tick, in sixteenths.
    pub decay16: i32,
    /// Ticks left; the light goes out when this reaches 0.
    pub ticks: u8,
    /// Who owns the slot (CL_AllocDlight's key): a new light with the same key replaces it.
    pub key: u8,
    pub color: [u8; 3],
    /// A frame has been built with this light in the table (`frame_built`). The byte
    /// sits in the struct's padding.
    pub shown: bool,
}

impl DLight {
    #[inline(always)]
    pub fn radius(&self) -> i32 {
        self.radius16 >> 4
    }
}

/// The table of lights.
#[derive(Clone, Copy)]
pub struct DLights {
    pub l: [DLight; SLOTS],
}

/// Key for a light nobody replaces (CL_AllocDlight(0)).
pub const KEY_NONE: u8 = 0;
/// Key of the player's muzzle light.
pub const KEY_PLAYER: u8 = 1;

/// Key of actor `pi`'s light (its muzzle flash or its glow).
pub const fn key_prop(pi: usize) -> u8 {
    2u8.wrapping_add(pi as u8)
}

/// Seconds in ticks at 20 Hz, at least one tick (a 0.01 s flash is still seen once).
pub const fn ticks(life_ms: u32) -> u8 {
    let t = (life_ms + 49) / 50;
    if t == 0 {
        1
    } else if t > 255 {
        255
    } else {
        t as u8
    }
}

impl DLights {
    /// TE_EXPLOSION with the default effect flags. NODAMAGE and NOFIREBALL
    /// affect the scripted entity, not the light flag in its client message.
    #[inline(never)]
    #[optimize(size)]
    pub fn explosion(&mut self, pos: [i32; 3]) {
        self.spawn(KEY_NONE, pos, 200, [250, 250, 150], 10, 800);
        self.spawn(KEY_NONE, pos, 150, [255, 190, 40], 1000, 200);
    }

    pub const fn new() -> Self {
        DLights {
            l: [DLight {
                pos: [0; 3],
                radius16: 0,
                decay16: 0,
                ticks: 0,
                key: 0,
                color: [0; 3],
                shown: false,
            }; SLOTS],
        }
    }

    /// Start a light (CL_AllocDlight): the slot with the same non-zero key, else a free
    /// one, else the one nearest its end. `radius` in units, `decay` in units per second,
    /// `life_ms` in milliseconds.
    pub fn spawn(
        &mut self,
        key: u8,
        pos: [i32; 3],
        radius: i32,
        color: [u8; 3],
        life_ms: u32,
        decay: i32,
    ) {
        let mut pick = usize::MAX;
        if key != KEY_NONE {
            let mut i = 0;
            while i < SLOTS {
                if self.l[i].key == key && self.l[i].ticks != 0 {
                    pick = i;
                    break;
                }
                i += 1;
            }
        }
        if pick == usize::MAX {
            let mut best = u8::MAX;
            let mut i = 0;
            while i < SLOTS {
                if self.l[i].ticks == 0 {
                    pick = i;
                    break;
                }
                if self.l[i].ticks <= best {
                    best = self.l[i].ticks;
                    pick = i;
                }
                i += 1;
            }
        }
        self.l[pick] = DLight {
            pos,
            radius16: radius << 4,
            // decay units/s over 20 ticks/s, in sixteenths: decay * 16 / 20.
            decay16: decay * 4 / 5,
            ticks: ticks(life_ms),
            key,
            color,
            shown: false,
        };
    }

    /// One 20 Hz tick: every light shrinks by its decay and counts down its life. A light
    /// on its last tick that no frame has shown yet waits as it is: the engine draws a
    /// new light in the client frame that made it before any decay can retire it, and
    /// several ticks can run here before one frame is built. Six lights once per tick:
    /// kept as one small loop (unrolled, the extra test cost 236 bytes of a 200 byte margin).
    #[inline(never)]
    #[optimize(size)]
    pub fn tick(&mut self) {
        let mut i = 0;
        while i < SLOTS {
            let d = &mut self.l[i];
            if d.ticks != 0 && (d.shown || d.ticks != 1) {
                d.ticks -= 1;
                d.radius16 -= d.decay16;
                if d.radius16 <= 0 || d.ticks == 0 {
                    d.ticks = 0;
                    d.radius16 = 0;
                }
            }
            i += 1;
        }
    }

    /// A frame has been built with the lights as they stand (the renderer calls this once
    /// per presented frame).
    #[inline(always)]
    pub fn frame_built(&mut self) {
        let mut i = 0;
        while i < SLOTS {
            self.l[i].shown = true;
            i += 1;
        }
    }

    /// The grey light the lights add at `p` for a studio model (the model path adds
    /// `radius - dist` to both its ambient and shade terms), scaled by each light's
    /// brightness, in the lightmap's 0..255 scale.
    pub fn model_add(&self, p: [i32; 3]) -> u32 {
        let mut sum = 0u32;
        let mut i = 0;
        while i < SLOTS {
            let d = &self.l[i];
            i += 1;
            if d.ticks == 0 {
                continue;
            }
            let r = d.radius();
            let a = falloff(r, [p[0] - d.pos[0], p[1] - d.pos[1], p[2] - d.pos[2]]);
            if a > 0 {
                sum += (a as u32 * luma(pack(d.color))) >> 8;
            }
        }
        sum
    }
}

impl Default for DLights {
    fn default() -> Self {
        Self::new()
    }
}

/// `radius - dist`, 0 outside the light: the linear falloff the engine's dynamic
/// lights use, `dist` the octagonal estimate of `|d|` (`approx_len`).
#[inline(always)]
pub fn falloff(radius: i32, d: [i32; 3]) -> i32 {
    let (ax, ay, az) = (d[0].abs(), d[1].abs(), d[2].abs());
    if ax >= radius || ay >= radius || az >= radius {
        return 0;
    }
    (radius - approx_len(ax, ay, az)).max(0)
}

/// `|(x, y, z)|` for non-negative components within 3% (largest plus 3/8 of the other
/// two): exact on an axis, 1.375 for (1,1,0) where the length is 1.414, 1.75 for (1,1,1)
/// where it is 1.732.
#[inline(always)]
pub fn approx_len(ax: i32, ay: i32, az: i32) -> i32 {
    let hi = ax.max(ay).max(az);
    hi + (((ax + ay + az - hi) * 3) >> 3)
}

/// A colour word 0x00BBGGRR from bytes.
#[inline(always)]
pub const fn pack(c: [u8; 3]) -> u32 {
    c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16
}

/// Luma of a colour word (0.30, 0.59, 0.11), the weights the room light has always used.
#[inline(always)]
pub fn luma(w: u32) -> u32 {
    ((w & 0xff) * 77 + (w >> 8 & 0xff) * 150 + (w >> 16 & 0xff) * 29) >> 8
}

/// `rgb` plus `add` per channel (each 0..255+), clamped at 255.
#[inline(always)]
pub fn add_rgb(rgb: u32, add: [u32; 3]) -> u32 {
    let r = ((rgb & 0xff) + add[0]).min(255);
    let g = ((rgb >> 8 & 0xff) + add[1]).min(255);
    let b = ((rgb >> 16 & 0xff) + add[2]).min(255);
    r | g << 8 | b << 16
}

/// The light at `p` inside the triangle `v` (x, z of each corner) whose corners carry
/// the lights `l`, and the light's gradient: `Some((light, gx, gz, det))` with the
/// gradient `(gx / det, gz / det)` per unit, or None when `p` is outside (or the triangle
/// has no area). Integer barycentric weights; corners within a few thousand units.
pub fn tri_light(p: [i32; 2], v: [[i32; 2]; 3], l: [i32; 3]) -> Option<(i32, i32, i32, i32)> {
    let (e1x, e1z) = (v[1][0] - v[0][0], v[1][1] - v[0][1]);
    let (e2x, e2z) = (v[2][0] - v[0][0], v[2][1] - v[0][1]);
    let det = e1x * e2z - e2x * e1z;
    if det == 0 {
        return None;
    }
    let (px, pz) = (p[0] - v[0][0], p[1] - v[0][1]);
    // p = v0 + s e1 + t e2: s = (p x e2) / det, t = (e1 x p) / det.
    let s = px * e2z - e2x * pz;
    let t = e1x * pz - px * e1z;
    let inside = if det > 0 {
        s >= 0 && t >= 0 && s + t <= det
    } else {
        s <= 0 && t <= 0 && s + t >= det
    };
    if !inside {
        return None;
    }
    let (d1, d2) = (l[1] - l[0], l[2] - l[0]);
    // s and t are below |det|: scale the weights to Q12 before the multiply.
    let sq = mul_div(s, 4096, det);
    let tq = mul_div(t, 4096, det);
    let light = l[0] + ((d1 * sq + d2 * tq) >> 12);
    // dL/dx = (d1 e2z - d2 e1z) / det, dL/dz = (e1x d2 - e2x d1) / det.
    let gx = d1 * e2z - d2 * e1z;
    let gz = e1x * d2 - e2x * d1;
    Some((light, gx, gz, det))
}

/// `a * b / c` in 32 bits: `a` and `c` lose low bits together until the product fits.
#[inline]
fn mul_div(mut a: i32, b: i32, mut c: i32) -> i32 {
    let lim = i32::MAX / b.abs().max(1);
    while a.abs() > lim && c.abs() > 1 {
        a >>= 1;
        c >>= 1;
    }
    if c == 0 {
        return 0;
    }
    a * b / c
}

/// The direction toward the light (Q12, unit, world: x, y up, z) for a studio model on a
/// floor whose light changes by `(gx / det, gz / det)` per unit, light in 0..255.
/// R_StudioDynamicLight without a sky or deluxe light samples the floor light 16 units
/// to each side and takes lightDir = (g0 - g1 - g2 + g3, g1 + g0 - g2 - g3, -1) with each
/// g the light over 256 (sum of r, g, b over 768): over 32 units that is -64 times the
/// gradient of light / 256, so the light falls from above, tilted toward the brighter
/// side by a quarter of the gradient per unit. `isqrt` is the caller's integer root.
pub fn light_dir(gx: i32, gz: i32, det: i32, isqrt: fn(i32) -> i32) -> [i16; 3] {
    if det == 0 {
        return [0, 4096, 0];
    }
    // Toward the light: (dL/dx / 4, 1, dL/dz / 4), Q12, each tilt kept within 4 (76 deg).
    let tx = mul_div(gx, 1024, det).clamp(-16384, 16384);
    let tz = mul_div(gz, 1024, det).clamp(-16384, 16384);
    let len = isqrt(((tx * tx) >> 4) + ((4096 * 4096) >> 4) + ((tz * tz) >> 4)) << 2;
    let len = len.max(1);
    [
        (tx * 4096 / len) as i16,
        (4096 * 4096 / len) as i16,
        (tz * 4096 / len) as i16,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn isqrt(v: i32) -> i32 {
        (v as f64).sqrt() as i32
    }

    fn any(t: &DLights) -> bool {
        t.l.iter().any(|d| d.ticks != 0)
    }

    #[test]
    fn falloff_is_radius_minus_distance() {
        assert_eq!(falloff(200, [0, 0, 0]), 200);
        assert_eq!(falloff(200, [50, 0, 0]), 150);
        assert_eq!(falloff(200, [0, -199, 0]), 1);
        assert_eq!(falloff(200, [200, 0, 0]), 0);
        assert_eq!(falloff(200, [150, 150, 0]), 0);
        // (100, 100, 0): 137 by the estimate, 141 by the length.
        assert_eq!(falloff(200, [100, 100, 0]), 63);
    }

    #[test]
    fn muzzle_flash_lives_two_ticks() {
        let mut t = DLights::new();
        t.spawn(1, [0; 3], 200, [255; 3], 100, 0);
        assert!(any(&t));
        // One frame per tick, as these lifetimes assume.
        t.frame_built();
        t.tick();
        assert!(any(&t));
        t.tick();
        assert!(!any(&t));
    }

    #[test]
    fn explosion_glow_decays_to_nothing() {
        let mut t = DLights::new();
        // TE_EXPLOSION's flash (200, 0.01 s, decay 800) and glow (150, 1 s, decay 200):
        // the Half-Life values. 350 is Quake's explosion light (which also lives 0.5 s).
        let beam = [843, -80, 757]; // c1a0c's first control-room blast
        t.explosion(beam);
        assert_eq!(t.l[0].pos, beam);
        assert_eq!(t.l[1].pos, beam);
        assert_eq!(t.l[0].radius(), 200);
        assert_eq!(t.l[1].radius(), 150);
        assert!(t.model_add(beam) > 0);
        assert_eq!(t.l[0].ticks, 1);
        assert_eq!(t.l[1].ticks, 20);
        t.frame_built();
        t.tick();
        assert_eq!(t.l[0].ticks, 0);
        assert_eq!(t.l[1].radius(), 140);
        let mut n = 1;
        while any(&t) {
            t.tick();
            n += 1;
        }
        // 10 units a tick from 150.
        assert_eq!(n, 15);
        assert_eq!(t.model_add(beam), 0);
    }

    /// Several simulation ticks can run before one frame is built (the c1a0c blasts run
    /// three to five). The 0.01 s flash is drawn in the client frame that created it at
    /// any frame rate, so it must still be alight when the next frame is built, and gone
    /// one tick after that frame.
    #[test]
    fn a_flash_is_never_retired_before_a_frame_has_shown_it() {
        let blast = [941, -21, 836]; // c1a0c door blast, first of the last pair
        let mut t = DLights::new();
        t.explosion(blast);
        // Four more ticks of the same burst, no frame yet.
        for _ in 0..4 {
            t.tick();
        }
        assert_eq!(t.l[0].ticks, 1, "flash retired unseen");
        assert_eq!(t.l[0].radius(), 200);
        // The glow keeps simulation time while it waits.
        assert_eq!(t.l[1].ticks, 16);
        assert_eq!(t.l[1].radius(), 110);
        t.frame_built();
        t.tick();
        assert_eq!(t.l[0].ticks, 0);
        assert_eq!(t.l[0].radius16, 0);
        assert_eq!(t.l[1].ticks, 15);

        // A frame built right after the spawning tick changes nothing: one tick of life.
        let mut t = DLights::new();
        t.explosion(blast);
        t.frame_built();
        t.tick();
        assert_eq!(t.l[0].ticks, 0);

        // The two tick muzzle light waits the same way at its last tick, and a light that
        // was shown is not held by later frames.
        let mut t = DLights::new();
        t.spawn(KEY_PLAYER, [0; 3], 200, [255; 3], 100, 0);
        t.tick();
        t.tick();
        t.tick();
        assert_eq!(t.l[0].ticks, 1, "muzzle light retired unseen");
        t.frame_built();
        t.tick();
        assert!(!any(&t));
        let mut t = DLights::new();
        t.spawn(KEY_PLAYER, [0; 3], 200, [255; 3], 100, 0);
        t.frame_built();
        t.tick();
        assert!(any(&t));
        t.tick();
        assert!(!any(&t));
    }

    #[test]
    fn same_key_replaces_and_full_table_takes_the_oldest() {
        let mut t = DLights::new();
        t.spawn(7, [0; 3], 100, [255; 3], 2000, 0);
        t.spawn(7, [5, 0, 0], 100, [255; 3], 2000, 0);
        assert_eq!(t.l.iter().filter(|d| d.ticks != 0).count(), 1);
        assert_eq!(t.l[0].pos[0], 5);
        let mut i = 0;
        while i < SLOTS {
            t.spawn(
                KEY_NONE,
                [i as i32; 3],
                100,
                [255; 3],
                1000 + i as u32 * 100,
                0,
            );
            i += 1;
        }
        assert_eq!(t.l.iter().filter(|d| d.ticks != 0).count(), SLOTS);
    }

    #[test]
    fn model_add_scales_by_brightness() {
        let mut t = DLights::new();
        t.spawn(KEY_NONE, [0; 3], 200, [255; 3], 100, 0);
        assert_eq!(t.model_add([100, 0, 0]), 99);
        assert_eq!(t.model_add([300, 0, 0]), 0);
    }

    #[test]
    fn tri_light_interpolates_and_rejects_outside() {
        let v = [[0, 0], [100, 0], [0, 100]];
        let l = [0, 100, 200];
        assert_eq!(tri_light([0, 0], v, l).unwrap().0, 0);
        assert_eq!(tri_light([50, 0], v, l).unwrap().0, 50);
        assert_eq!(tri_light([0, 50], v, l).unwrap().0, 100);
        assert_eq!(tri_light([25, 25], v, l).unwrap().0, 75);
        assert!(tri_light([60, 60], v, l).is_none());
        // Either winding.
        let w = [[0, 0], [0, 100], [100, 0]];
        assert_eq!(tri_light([25, 25], w, [0, 200, 100]).unwrap().0, 75);
        let (_, gx, gz, det) = tri_light([10, 10], v, l).unwrap();
        assert_eq!((gx / det, gz / det), (1, 2));
    }

    #[test]
    fn light_dir_leans_toward_the_bright_side() {
        assert_eq!(light_dir(0, 0, 1, isqrt), [0, 4096, 0]);
        // Brighter toward +x by 4 per unit: tilt 1, 45 degrees.
        let d = light_dir(4, 0, 1, isqrt);
        assert!((d[0] - 2896).abs() < 8 && (d[1] - 2896).abs() < 8 && d[2] == 0);
        let d = light_dir(0, -2, 1, isqrt);
        assert!(d[2] < 0 && d[1] > 3600);
    }

    #[test]
    fn add_rgb_clamps_per_channel() {
        assert_eq!(add_rgb(0x00_80_40_20, [10, 20, 200]), 0x00_ff_54_2a);
    }
}
