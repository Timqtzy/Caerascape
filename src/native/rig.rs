use super::*;
use glam::{Affine2, Vec2};
struct Data(Vec<u8>);
impl Data {
    fn u(&self, i: usize) -> R<usize> {
        Ok(u32::from_le_bytes(
            self.0
                .get(i..i + 4)
                .ok_or("Incomplete MDL")?
                .try_into()
                .unwrap(),
        ) as usize)
    }
    fn f(&self, i: usize) -> R<f32> {
        Ok(f32::from_bits(self.u(i)? as _))
    }
    fn end(&self, i: usize) -> R<usize> {
        self.0
            .get(i..)
            .and_then(|s| s.iter().position(|x| *x == 0))
            .map(|n| i + n + 1)
            .ok_or("Invalid MDL string".into())
    }
    fn marker(&self, s: &[u8]) -> R<usize> {
        self.0
            .windows(s.len())
            .position(|v| v == s)
            .ok_or("Missing skeleton section".into())
    }
}
struct Bone {
    parent: usize,
    local: Affine2,
    bind: Affine2,
}
struct VertexData {
    pos: Vec2,
    uv: [f32; 2],
    joints: [usize; 4],
    weights: [f32; 4],
}
struct Track {
    mode: String,
    fps: f32,
    n: f32,
    channels: Vec<(usize, usize)>,
    offset: f32,
    weight: f32,
}
pub struct Rig {
    data: Data,
    bones: Vec<Bone>,
    verts: Vec<VertexData>,
    pub indices: Vec<u16>,
    tracks: Vec<Track>,
}
impl Rig {
    pub fn read(path: &Path, layers: &V) -> R<Self> {
        let b = Data(std::fs::read(path).map_err(err)?);
        let old = b.0.starts_with(b"MDLV0014");
        let stride = if old { 52 } else { 80 };
        let start = b.end(21)? + if old { 4 } else { 32 };
        let n = b.u(start)? / stride;
        if n > 65535 {
            return Err("Too many puppet vertices".into());
        }
        let ip = start + 4 + b.u(start)?;
        let mut indices = vec![];
        for chunk in
            b.0.get(ip + 4..ip + 4 + b.u(ip)?)
                .ok_or("Incomplete puppet mesh")?
                .chunks_exact(2)
        {
            let j = u16::from_le_bytes([chunk[0], chunk[1]]);
            if j as usize >= n {
                return Err("Invalid puppet index".into());
            }
            indices.push(j)
        }
        let mut verts = Vec::new();
        for j in 0..n {
            let i = start + 4 + stride * j;
            let end = i + stride;
            let mut v = VertexData {
                pos: Vec2::new(b.f(i)?, b.f(i + 4)?),
                uv: [b.f(end - 8)?, b.f(end - 4)?],
                joints: [0; 4],
                weights: [0.; 4],
            };
            for l in 0..4 {
                v.joints[l] = b.u(end - 40 + l * 4)?;
                v.weights[l] = b.f(end - 24 + l * 4)?
            }
            verts.push(v)
        }
        let sk = b.marker(b"MDLS")?;
        let mut i = sk + 17;
        let mut bones: Vec<Bone> = vec![];
        for _ in 0..b.u(sk + 13)? {
            i = b.end(i)?;
            let parent = b.u(i + 4)?;
            i += 12;
            let local = Affine2::from_cols_array(&[
                b.f(i)?,
                b.f(i + 4)?,
                b.f(i + 16)?,
                b.f(i + 20)?,
                b.f(i + 48)?,
                b.f(i + 52)?,
            ]);
            let world = bones
                .get(parent)
                .map_or(local, |p| p.bind.inverse() * local);
            bones.push(Bone {
                parent,
                local,
                bind: world.inverse(),
            });
            i = b.end(i + 64)?;
        }
        let an = b.marker(b"MDLA")?;
        let mut tracks = vec![];
        for l in arr(layers) {
            if val(&l["visible"]) == false {
                continue;
            }
            let id = l["animation"].as_u64().unwrap_or_default() as usize;
            for p in an + 17..b.0.len().saturating_sub(24) {
                if b.u(p)? != id || b.u(p + 4)? != 0 {
                    continue;
                }
                let a = b.end(p + 8)?;
                let mut k = b.end(a)?;
                let mode = String::from_utf8_lossy(&b.0[a..k - 1]).into_owned();
                let fps = b.f(k)?;
                let count = b.u(k + 4)?;
                if b.u(k + 12)? != bones.len() || fps <= 0. || count == 0 || count > 20000 {
                    continue;
                }
                k += 16;
                let mut channels = vec![];
                for _ in &bones {
                    let len = b.u(k + 4)?;
                    channels.push((k + 8, len / 36));
                    k += 8 + len;
                    if k > b.0.len() {
                        return Err("Invalid track offset".into());
                    }
                }
                tracks.push(Track {
                    mode,
                    fps: fps * num(&l["rate"], 1.),
                    n: count as f32,
                    channels,
                    offset: num(&l["visible"]["scriptproperties"]["percentage"], 0.),
                    weight: num(&l["blend"], 1.),
                });
                break;
            }
        }
        Ok(Self {
            data: b,
            bones,
            verts,
            indices,
            tracks,
        })
    }
    pub fn pose(&self, t: f32) -> R<Vec<Vertex>> {
        let mut worlds: Vec<Affine2> = Vec::new();
        let mut skin = vec![];
        for (j, b) in self.bones.iter().enumerate() {
            let (base_s, base_r, base_p) = b.local.to_scale_angle_translation();
            let (mut s, mut r, mut p) = (base_s, base_r, base_p);
            for tr in &self.tracks {
                let (at, len) = tr.channels[j];
                if len == 0 {
                    continue;
                }
                let tick = t * tr.fps + tr.n * tr.offset;
                let f = match tr.mode.as_str() {
                    "mirror" => tr.n - (tick.rem_euclid(2. * tr.n) - tr.n).abs(),
                    "loop" => tick.rem_euclid(tr.n),
                    _ => tick,
                }
                .clamp(0., (len - 1) as f32);
                let i = at + 36 * f as usize;
                let next = (i + 36).min(at + (len - 1) * 36);
                let read = |o: usize| -> R<f32> {
                    let a = self.data.f(i + o)?;
                    Ok(a + (self.data.f(next + o)? - a) * f.fract())
                };
                p += (Vec2::new(read(0)?, read(4)?) - base_p) * tr.weight;
                r += (read(20)? - base_r) * tr.weight;
                s += (Vec2::new(read(24)?, read(28)?) - base_s) * tr.weight;
            }
            let local = Affine2::from_scale_angle_translation(s, r, p);
            let world = worlds.get(b.parent).map_or(local, |v| *v * local);
            worlds.push(world);
            skin.push(world * b.bind)
        }
        Ok(self
            .verts
            .iter()
            .map(|v| {
                let mut p = Vec2::ZERO;
                let mut total = 0.;
                for (j, w) in v.joints.into_iter().zip(v.weights) {
                    if w != 0.
                        && let Some(m) = skin.get(j)
                    {
                        p += m.transform_point2(v.pos) * w;
                        total += w;
                    }
                }
                if total > 0. {
                    p /= total
                } else {
                    p = v.pos
                }
                [p.x, p.y, v.uv[0], v.uv[1]]
            })
            .collect())
    }
}
