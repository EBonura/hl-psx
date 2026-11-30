//! Studio model reader: sequence labels, events and blending, straight from
//! the player's own `.mdl` (version 10).

use std::path::Path;

pub struct Event {
    pub frame: i32,
    pub id: i32,
    pub options: String,
}

pub struct Seq {
    pub index: usize,
    pub label: String,
    pub fps: f32,
    pub frames: i32,
    pub activity: i32,
    pub blends: i32,
    pub events: Vec<Event>,
    /// STUDIO_LOOPING is bit 0.
    pub flags: i32,
    pub actweight: i32,
    pub motiontype: i32,
    pub seqgroup: i32,
}

/// A bone controller: bone, type (STUDIO_X/Y/Z/XR/YR/ZR, STUDIO_RLOOP), range, rest, index (4 = mouth).
pub struct Controller {
    pub bone: i32,
    pub kind: i32,
    pub start: f32,
    pub end: f32,
    pub index: i32,
}

pub struct BodyPart {
    pub name: String,
    pub models: Vec<String>,
}

#[derive(Default)]
pub struct Model {
    pub seqs: Vec<Seq>,
    pub bone_controllers: Vec<(i32, i32)>,
    pub controllers: Vec<Controller>,
    pub bodyparts: Vec<BodyPart>,
    /// (name, bone)
    pub attachments: Vec<(String, i32)>,
    pub bones: i32,
    pub hitboxes: i32,
    pub seqgroups: i32,
    pub textures: i32,
    pub skinrefs: i32,
    pub skinfamilies: i32,
    pub flags: i32,
}

fn i32le(d: &[u8], o: usize) -> Option<i32> {
    Some(i32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?))
}

fn f32le(d: &[u8], o: usize) -> Option<f32> {
    Some(f32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?))
}

fn cstr(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).to_string()
}

pub fn load(path: &Path) -> Result<Model, String> {
    let d = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&d).ok_or_else(|| format!("{}: not a version 10 studio model", path.display()))
}

pub fn parse(d: &[u8]) -> Option<Model> {
    if d.get(0..4)? != b"IDST" {
        return None;
    }
    let bc_n = i32le(d, 148)? as usize;
    let bc_o = i32le(d, 152)? as usize;
    let n = i32le(d, 164)? as usize;
    let t = i32le(d, 168)? as usize;
    let mut m = Model::default();
    m.flags = i32le(d, 136)?;
    m.bones = i32le(d, 140)?;
    m.hitboxes = i32le(d, 156)?;
    m.seqgroups = i32le(d, 172)?;
    m.textures = i32le(d, 180)?;
    m.skinrefs = i32le(d, 192)?;
    m.skinfamilies = i32le(d, 196)?;
    for c in 0..bc_n {
        let o = bc_o + c * 24;
        // mstudiobonecontroller_t: bone, type, start, end, rest, index
        m.bone_controllers
            .push((i32le(d, o + 4)?, i32le(d, o + 20)?));
        m.controllers.push(Controller {
            bone: i32le(d, o)?,
            kind: i32le(d, o + 4)?,
            start: f32le(d, o + 8)?,
            end: f32le(d, o + 12)?,
            index: i32le(d, o + 20)?,
        });
    }
    // mstudiobodyparts_t (76 bytes): name[64], nummodels, base, modelindex;
    // mstudiomodel_t (112 bytes) starts with name[64].
    let (bp_n, bp_o) = (i32le(d, 204)?.max(0) as usize, i32le(d, 208)? as usize);
    for b in 0..bp_n {
        let o = bp_o + b * 76;
        let n = i32le(d, o + 64)?.max(0) as usize;
        let mi = i32le(d, o + 72)? as usize;
        let models = (0..n)
            .map(|k| {
                d.get(mi + k * 112..mi + k * 112 + 64)
                    .map(cstr)
                    .unwrap_or_default()
            })
            .collect();
        m.bodyparts.push(BodyPart {
            name: cstr(d.get(o..o + 64)?),
            models,
        });
    }
    // mstudioattachment_t (88 bytes): name[32], type, bone, ...
    let (at_n, at_o) = (i32le(d, 212)?.max(0) as usize, i32le(d, 216)? as usize);
    for a in 0..at_n {
        let o = at_o + a * 88;
        m.attachments
            .push((cstr(d.get(o..o + 32)?), i32le(d, o + 36)?));
    }
    for s in 0..n {
        let o = t + s * 176;
        let ne = i32le(d, o + 48)? as usize;
        let eo = i32le(d, o + 52)? as usize;
        let mut events = Vec::new();
        for e in 0..ne {
            let p = eo + e * 76;
            events.push(Event {
                frame: i32le(d, p)?,
                id: i32le(d, p + 4)?,
                options: cstr(d.get(p + 12..p + 76)?),
            });
        }
        m.seqs.push(Seq {
            index: s,
            label: cstr(d.get(o..o + 32)?),
            fps: f32le(d, o + 32)?,
            frames: i32le(d, o + 56)?,
            activity: i32le(d, o + 40)?,
            blends: i32le(d, o + 120)?,
            events,
            flags: i32le(d, o + 36)?,
            actweight: i32le(d, o + 44)?,
            motiontype: i32le(d, o + 68)?,
            seqgroup: i32le(d, o + 156)?,
        });
    }
    Some(m)
}
