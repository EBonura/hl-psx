//! Alternate LTO identities observed with nightly-2026-03-25 on Linux arm64.
//! Select by the link, not the host OS. Never learn a fingerprint from the
//! build being checked. The SDK still checks the complete recorded placement
//! against the image and checks every placed address after relinking.

const OLD_PACKET: &str =
    "<psx_engine::render::PrimitivePacketArena>::push_packet::<psx_gpu::prim::TriTexturedGouraud>";
const NEW_PACKET: &str =
    "<psx_engine::render::PrimitivePacketArena>::push_packet::<psx_goldsrc::fx::Packet>";
const NEXT: &str = "core::str::validations::next_code_point::<core::slice::iter::Iter<u8>>";

pub fn folded(layout: &str, map: &str) -> Option<String> {
    if map.contains(OLD_PACKET) || !map.contains(NEW_PACKET) {
        return None;
    }
    // push_packet folded onto a different identical instance (same 46 words).
    // next_code_point has the same 47 instructions with its empty return
    // moved from words 45..47 to 12..14 and two branches retargeted.
    // Only the empty return has samples in the reordered part of the body.
    Some(
        layout
            .replace(OLD_PACKET, NEW_PACKET)
            .replace(
                &format!("{NEXT} @psx_font"),
                &format!("{NEXT} @psx_goldsrc"),
            )
            .replace("473f2913f928b58e", "2fa78760b2c7c1c1")
            .replace("11:621 45:27 46:27", "11:621 12:27 13:27"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_addresses_and_moves_only_observed_samples() {
        let layout = format!(
            "f 473f2913f928b58e 47 {NEXT} @psx_font\n\
             w 11:621 45:27 46:27\n\
             c 730 61 {OLD_PACKET} @hl_psx\n\
             o 473f2913f928b58e 47 80043e80 {NEXT} @psx_font\n\
             o c97cef075c212cda 46 8001d950 {OLD_PACKET} @hl_psx"
        );
        assert!(folded(&layout, OLD_PACKET).is_none());
        assert!(folded(&layout, "").is_none());
        assert_eq!(
            folded(&layout, NEW_PACKET).unwrap(),
            format!(
                "f 2fa78760b2c7c1c1 47 {NEXT} @psx_goldsrc\n\
                 w 11:621 12:27 13:27\n\
                 c 730 61 {NEW_PACKET} @hl_psx\n\
                 o 2fa78760b2c7c1c1 47 80043e80 {NEXT} @psx_goldsrc\n\
                 o c97cef075c212cda 46 8001d950 {NEW_PACKET} @hl_psx"
            )
        );
    }
}
