//! All uploaded slots are opaque indexed textures with neutral tint. Blending
//! and tint are per draw. Keep only the fields shared by the material and GPU
//! packet, preserving the window in packet order for the world renderer.
use psx_gpu::material::{TextureMaterial, TextureWindow, TexturedGouraudPacketMaterial};

#[derive(Copy, Clone)]
pub struct TexSlot {
    window: u32,
    clut: u16,
    page: u8,
    /// Solid colour walls need a rearward ordering bias.
    pub backdrop: bool,
}

const _: () = assert!(core::mem::size_of::<TexSlot>() == 8);

/// The uploader rejects CLUT zero. An empty slot has no palette, even
/// before boot, and still yields the ordinary neutral fallback material.
pub const EMPTY_SLOT: TexSlot = TexSlot {
    window: 0,
    clut: 0,
    page: 0,
    backdrop: false,
};

impl TexSlot {
    pub fn indexed(clut: u16, page: u16, win: TextureWindow, backdrop: bool) -> Option<Self> {
        // Page position in bits 0..4 and 4/8-bit selector in bit 7.
        // Reject other formats or pre-applied blend and dither flags.
        if clut == 0 || page & !0x9f != 0 {
            return None;
        }
        Some(Self {
            window: win.word() & !TextureWindow::NONE.word(),
            clut,
            page: page as u8,
            backdrop,
        })
    }

    #[inline(always)]
    pub fn valid(&self) -> bool {
        self.clut != 0
    }

    #[inline(always)]
    pub fn packet(&self) -> TexturedGouraudPacketMaterial {
        TexturedGouraudPacketMaterial {
            tex_window_word: self.window | TextureWindow::NONE.word(),
            color0_command_word: TextureMaterial::new(0, 0).textured_polygon_command(true, false),
            clut_high_word: (self.clut as u32) << 16,
            tpage_high_word: (self.page as u32) << 16,
        }
    }

    #[inline(never)]
    pub fn material(&self) -> TextureMaterial {
        let field = |shift: u32| ((self.window >> shift) & 31) as u8;
        TextureMaterial::new(self.clut, self.page as u16).with_texture_window(TextureWindow::new(
            field(0),
            field(5),
            field(10),
            field(15),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use psx_gpu::material::{BlendMode, TexturedPacketMaterial};

    fn check(slot: TexSlot, expected: TextureMaterial) {
        assert_eq!(slot.material(), expected);
        assert_eq!(
            slot.packet(),
            TexturedGouraudPacketMaterial::from_texture(expected)
        );
        for mode in [
            BlendMode::Opaque,
            BlendMode::Average,
            BlendMode::Add,
            BlendMode::Subtract,
            BlendMode::AddQuarter,
        ] {
            let draw = |m: TextureMaterial| m.with_blend_mode(mode).with_tint((150, 140, 110));
            let a = draw(slot.material());
            let b = draw(expected);
            assert_eq!(
                TexturedPacketMaterial::from_texture(a),
                TexturedPacketMaterial::from_texture(b)
            );
            assert_eq!(
                a.textured_gouraud_packet_material(),
                b.textured_gouraud_packet_material()
            );
            assert_eq!(a.textured_rect_header(), b.textured_rect_header());
        }
    }

    #[test]
    fn empty_and_invalid_slots_cannot_appear_as_loaded_textures() {
        assert!(!EMPTY_SLOT.valid());
        assert!(!EMPTY_SLOT.backdrop);
        check(EMPTY_SLOT, TextureMaterial::new(0, 0));
        for page in [0, 31, 128, 159] {
            assert!(TexSlot::indexed(0, page, TextureWindow::NONE, false).is_none());
        }
        for page in [32, 64, 256, 512, u16::MAX] {
            assert!(TexSlot::indexed(1, page, TextureWindow::NONE, false).is_none());
        }
    }

    #[test]
    fn indexed_pages_palettes_and_tiles_match_the_original_gpu_words() {
        let mut cases = 0;
        for page in (0..32).chain(128..160) {
            for i in 0..32u8 {
                let win = TextureWindow::new(i, 31 - i, (i + 7) & 31, (i + 19) & 31);
                for clut in [1, 0x7800, 0x7fd3, 0x7fff] {
                    for backdrop in [false, true] {
                        let slot = TexSlot::indexed(clut, page, win, backdrop).unwrap();
                        assert!(slot.valid());
                        assert_eq!(slot.backdrop, backdrop);
                        check(
                            slot,
                            TextureMaterial::opaque(clut, page, (128, 128, 128))
                                .with_texture_window(win),
                        );
                        cases += 1;
                    }
                }
            }
        }
        assert_eq!(cases, 16384);
    }
}
