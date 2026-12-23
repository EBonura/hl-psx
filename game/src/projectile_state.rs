//! The in-flight bodies kept by a manual save. Preserve slot numbers because
//! collision order and the slot chosen for the next projectile depend on them.
pub(crate) const MAX_PROJECTILES: usize = 12;
#[cfg(not(target_arch = "mips"))]
pub(crate) const MAX_BYTES: usize = 2 + MAX_PROJECTILES * 40;

// One 40-byte PS1 record, with no padding. Integer fields are little-endian
// on both PS1 and the host. Validate both bools before interpreting card data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(C)]
pub(crate) struct Projectile {
    pub pos: [i32; 3],
    pub vel: [i32; 3],
    /// Rocket heading, or grenade age, next impact and warning latch.
    pub dir: [i16; 3],
    pub kind: u8,
    pub damage: u8,
    pub life: u8,
    /// Floor touch age for lobbed bodies, hornet flags, or guided rocket mode.
    pub aux: u8,
    /// Enemy grenade Q4 integration.
    pub remainder: [i8; 3],
    /// An enemy shot cannot hit its own shooter.
    pub owner: u8,
    pub active: bool,
    pub from_enemy: bool,
}
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(cfg!(target_endian = "little"));
    assert!(size_of::<Projectile>() == 40);
    assert!(offset_of!(Projectile, kind) == 30);
    assert!(offset_of!(Projectile, active) == 38);
    assert!(offset_of!(Projectile, from_enemy) == 39);
    assert!(MAX_PROJECTILES <= 16);
};

impl Projectile {
    pub const ZERO: Self = Self {
        pos: [0; 3],
        vel: [0; 3],
        dir: [0; 3],
        kind: 0,
        damage: 0,
        life: 0,
        aux: 255,
        remainder: [0; 3],
        owner: 254,
        active: false,
        from_enemy: false,
    };

    #[inline]
    pub fn bytes(&self) -> &[u8; 40] {
        // SAFETY: all 40 bytes are initialized fields, including the bools.
        unsafe { &*core::ptr::from_ref(self).cast() }
    }

    #[inline]
    pub fn decode(bytes: &[u8; 40]) -> Option<Self> {
        if bytes[38] != 1 || bytes[39] > 1 || bytes[30] > 13 {
            return None;
        }
        // SAFETY: all integer bit patterns are valid; the two bools were
        // checked above. The packed store may begin at an odd address.
        let shot = unsafe { core::ptr::from_ref(bytes).cast::<Self>().read_unaligned() };
        if shot
            .pos
            .iter()
            .chain(shot.vel.iter())
            .any(|v| v.unsigned_abs() > 32767)
        {
            return None;
        }
        Some(shot)
    }
}
