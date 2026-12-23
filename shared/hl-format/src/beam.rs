//! Twenty player hitboxes in the map and sampled collision poses in two
//! 16-bit VRAM pages. A single 64 by 4 rectangle reads one complete pose.
pub const PLAYER: u16 = 8;
pub const BOXES: usize = 20;
pub const SCALE: i32 = 16;
pub const UNARMED: usize = 108;
pub const JUMP: usize = UNARMED + 4;
pub const FRAMES: usize = JUMP + 6;

#[repr(C)]
pub struct Transform {
    pub rotation: [[i16; 3]; 3],
    pub translation: [i16; 3],
}

pub type Bounds = [[[i16; 3]; 2]; BOXES];
pub type Pose = [Transform; BOXES];
pub const BOUNDS_BYTES: usize = core::mem::size_of::<Bounds>();
pub const POSE_BYTES: usize = core::mem::size_of::<Pose>();
pub const BYTES: usize = BOUNDS_BYTES + POSE_BYTES * FRAMES;
pub const WIDTH: usize = 128;
pub const HEIGHT: usize = 4 * FRAMES.div_ceil(2);
pub const VRAM_BYTES: usize = WIDTH * HEIGHT * 2;
pub const MAGIC: &[u8; 4] = b"HBP1";
const _: () = assert!(POSE_BYTES == 480 && HEIGHT <= 256 && BOUNDS_BYTES == 240);

#[inline]
pub const fn tile(frame: usize) -> (u16, u16) {
    (((frame & 1) * 64) as u16, ((frame >> 1) * 4) as u16)
}

pub const fn word_offset(frame: usize, word: usize) -> usize {
    let (x, y) = tile(frame);
    (y as usize + word / 64) * WIDTH + x as usize + word % 64
}

/// Three weapon stances, standing or crouched. Each has its low,
/// level and high aim, each with two breathing and four attack samples.
#[inline(always)]
pub const fn stance(weapon: usize, duck: bool, view: usize) -> usize {
    ((weapon * 2 + duck as usize) * 3 + view) * 6
}
