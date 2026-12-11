//! Wheel space swept by a pinion-form hob on the actual two offset shafts.
//! At a fixed wheel (radius, axial station), eliminate the drive angle:
//! each admissible spatial azimuth gives an interval in the rotating wheel.
use super::Layout;
use crate::spur::{Invalid, invalid, tr};
use std::f64::consts::{PI, TAU};

const TABLE: usize = 96;
const DEPTH: usize = 12;
const SCAN: usize = 48;

fn bad() -> Invalid {
    invalid(
        "axis_offset_mm",
        tr(
            "Не удаётся получить непрерывную впадину и вершину зуба гипоидного колеса. Измените смещение, угол линии или ширину венца.",
            "Cannot obtain a continuous root and tooth tip of the hypoid wheel. Change the offset, trace angle, or face width.",
        ),
    )
}

struct Hob {
    u0: f64,
    u1: f64,
    cos_d: f64,
    sin_s: f64,
    cos_s: f64,
    offset: f64,
    ratio: f64,
    tip: f64,
    cutting_tip: f64,
    delta: f64,
    outer_distance: f64,
    tip_height: f64,
    nose_height: f64,
    nose_slope: f64,
    root: f64,
    base: f64,
    pitch: f64,
    phase: Vec<f64>,
    shift: Vec<f64>,
    half: Vec<f64>,
}

fn lerp(table: &[f64], f: f64) -> f64 {
    let x = f.clamp(0.0, 1.0) * TABLE as f64;
    let i = (x as usize).min(TABLE - 1);
    table[i] + (x - i as f64) * (table[i + 1] - table[i])
}

impl Hob {
    fn new(l: &Layout) -> Result<Self, Invalid> {
        let re = l.reference.outer_distance;
        let m = l.spec.outer_module;
        let delta = l.reference.pitch_angle_deg[0].to_radians();
        let (sd, cd) = delta.sin_cos();
        let base = (sd * l.spec.pressure_angle_deg.to_radians().cos()).asin();
        let tip = delta + (m / re).atan();
        let root = delta - (1.25 * m / re).atan();
        let inv = |p: f64| {
            let t = (p.cos() / base.cos()).clamp(-1.0, 1.0).acos();
            t / base.sin() - t.sin().atan2(base.sin() * t.cos())
        };
        let pitch = TAU / f64::from(l.spec.teeth[1]);
        let h0 = PI / (2.0 * f64::from(l.spec.teeth[0])) + inv(delta);
        let half = (0..=TABLE)
            .map(|j| h0 - inv(base + (tip - base) * j as f64 / TABLE as f64))
            .collect();
        // The virtual tool extends past the physical faces for entry/exit.
        // Never extrapolate a circular trace across its singularity.
        let toe = re - l.spec.face_width;
        let extra = (0.5 * l.spec.face_width + 2.0 * m).min(0.4 * toe);
        let mut u0 = toe - extra;
        let mut u1 = re + extra;
        while l.angle(u0).is_err() && toe - u0 > 1e-8 {
            u0 = (u0 + toe) / 2.0;
        }
        while l.angle(u1).is_err() && u1 - re > 1e-8 {
            u1 = (u1 + re) / 2.0;
        }
        let d = l.screw_offsets()[0];
        let mut phase = Vec::with_capacity(TABLE + 1);
        let mut shift = Vec::with_capacity(TABLE + 1);
        for j in 0..=TABLE {
            let u = u0 + (u1 - u0) * j as f64 / TABLE as f64;
            phase.push(d.atan2(u * sd) + l.angle(u)? / sd);
            shift.push((u * sd).hypot(d) - u * sd);
        }
        let htip = h0 - inv(tip);
        if !htip.is_finite() || htip <= 0.0 {
            return Err(bad());
        }
        let d_half_dh = -(tip.sin().powi(2) - base.sin().powi(2)).sqrt() / (base.sin() * tip.sin())
            * (tip - delta).cos().powi(2)
            / re;
        let nose_height = 0.25 * m;
        let nose_slope = -d_half_dh * nose_height / htip;
        let (sin_s, cos_s) = l.spec.shaft_angle_deg.to_radians().sin_cos();
        Ok(Self {
            u0,
            u1,
            cos_d: cd,
            sin_s,
            cos_s,
            offset: l.offset,
            ratio: f64::from(l.spec.teeth[0]) / f64::from(l.spec.teeth[1]),
            tip,
            cutting_tip: delta + (1.25 * m / re).atan(),
            delta,
            outer_distance: re,
            tip_height: m,
            nose_height,
            nose_slope,
            root,
            base,
            pitch,
            phase,
            shift,
            half,
        })
    }

    fn half_at(&self, p: f64) -> f64 {
        if p <= self.tip {
            return lerp(&self.half, (p - self.base) / (self.tip - self.base));
        }
        // Beyond the real tooth tip, taper only the clearance cutter. The denominator matches the involute slope at the join.
        let x = ((self.outer_distance * (p - self.delta).tan() - self.tip_height)
            / self.nose_height)
            .clamp(0.0, 1.0);
        self.half[TABLE] * ((1.0 - x) * (1.0 + x)).sqrt() / (1.0 + self.nose_slope * x)
    }

    fn tool_coords(&self, z: f64, r: f64, t: f64) -> (f64, f64, f64, f64, f64) {
        let (s, c) = t.sin_cos();
        let wx = z * self.sin_s - r * c * self.cos_s;
        let wy = self.offset - r * s;
        let wz = z * self.cos_s + r * c * self.sin_s;
        let u = wz / self.cos_d;
        let p = (wx.hypot(wy) - lerp(&self.shift, (u - self.u0) / (self.u1 - self.u0))).atan2(wz);
        (wx, wy, wz, u, p)
    }

    fn at(&self, z: f64, r: f64, t: f64) -> Option<[f64; 2]> {
        let (wx, wy, _, u, p) = self.tool_coords(z, r, t);
        if u < self.u0 - 1e-9 || u > self.u1 + 1e-9 || wx <= 0.0 {
            return None;
        }
        let f = (u - self.u0) / (self.u1 - self.u0);
        if p > self.cutting_tip {
            return None;
        }
        // A blank reaching into the solid pinion core has no surviving tooth.
        if p < self.root {
            return Some([-self.pitch, self.pitch]);
        }
        let h = self.half_at(p);
        let mid = t + self.ratio * (wy.atan2(wx) - lerp(&self.phase, f));
        Some([mid - self.ratio * h, mid + self.ratio * h])
    }

    fn bounds(&self, z: f64, r: f64) -> Result<Option<[f64; 2]>, Invalid> {
        let c = (self.u0 * self.cos_d - z * self.cos_s) / (r * self.sin_s);
        if c >= 1.0 {
            return Ok(None);
        }
        let limit = c.max(-1.0).acos();
        let step = 2.0 * limit / SCAN as f64;
        let mut bounds = [f64::INFINITY, f64::NEG_INFINITY];
        let mut where_best = [0.0; 2];
        let update = |t: f64, v: [f64; 2], bounds: &mut [f64; 2], where_best: &mut [f64; 2]| {
            if v[0] < bounds[0] {
                bounds[0] = v[0];
                where_best[0] = t;
            }
            if v[1] > bounds[1] {
                bounds[1] = v[1];
                where_best[1] = t;
            }
        };
        let mut previous = false;
        for j in 0..=SCAN {
            let t = -limit + j as f64 * step;
            let v = self.at(z, r, t);
            if j > 0 && previous != v.is_some() {
                // Include the limiting tip and end cutting edges, not just
                // interior stationary points of the rolling flank.
                let (mut a, mut b) = (t - step, t);
                for _ in 0..14 {
                    let mid = (a + b) / 2.0;
                    if self.at(z, r, mid).is_some() == previous {
                        a = mid;
                    } else {
                        b = mid;
                    }
                }
                let edge = if v.is_some() { b } else { a };
                if let Some(edge_v) = self.at(z, r, edge) {
                    update(edge, edge_v, &mut bounds, &mut where_best);
                }
            }
            if let Some(v) = v {
                update(t, v, &mut bounds, &mut where_best);
            }
            previous = v.is_some();
        }
        if !bounds[0].is_finite() {
            if self.offset == 0.0 {
                return Ok(None);
            }
            // Near tangency the narrow nose branch can fit between angular scan nodes.
            let miss = |t: f64| {
                let (x, _, wz, u, p) = self.tool_coords(z, r, t);
                ((p - self.cutting_tip) * wz.abs())
                    .max((self.u0 - u) * self.cos_d)
                    .max((u - self.u1) * self.cos_d)
                    .max(-x)
            };
            let k = (0..=SCAN)
                .min_by(|&i, &j| {
                    miss(-limit + i as f64 * step).total_cmp(&miss(-limit + j as f64 * step))
                })
                .unwrap();
            let left = -limit + k.saturating_sub(1) as f64 * step;
            let right = -limit + (k + 1).min(SCAN) as f64 * step;
            let (mut a, mut b) = (left, right);
            for _ in 0..36 {
                let x = (2. * a + b) / 3.;
                let y = (a + 2. * b) / 3.;
                if miss(x) <= miss(y) { b = y } else { a = x }
            }
            let t = (a + b) * 0.5;
            let Some(v) = self.at(z, r, t) else { return Ok(None) };
            update(t, v, &mut bounds, &mut where_best);
            for boundary in [left, right] {
                let (mut inside, mut outside) = (t, boundary);
                for _ in 0..22 {
                    let mid = (inside + outside) * 0.5;
                    if let Some(v) = self.at(z, r, mid) {
                        inside = mid;
                        update(mid, v, &mut bounds, &mut where_best);
                    } else {
                        outside = mid;
                    }
                }
            }
        }
        for side in 0..2 {
            let mut dt = step * 0.5;
            for _ in 0..8 {
                let center = where_best[side];
                for t in [center - dt, center + dt] {
                    if t.abs() <= limit
                        && let Some(v) = self.at(z, r, t)
                    {
                        update(t, v, &mut bounds, &mut where_best);
                    }
                }
                dt *= 0.5;
            }
        }
        Ok(Some(bounds))
    }
}

const ROOT_BAND: usize = 3;
const NOSE_STEPS: usize = 6;

fn hypoid_radii(hob: &Hob, z: f64, root: f64, tip: f64) -> Result<Vec<f64>, Invalid> {
    let step = (tip - root) / DEPTH as f64;
    let at = |j: usize| root + (tip - root) * j as f64 / DEPTH as f64;
    let anchor = at(ROOT_BAND);
    if hob.bounds(z, anchor)?.is_none() {
        return Err(bad());
    }
    let bottom = if hob.bounds(z, root)?.is_some() {
        root
    } else {
        let (mut empty, mut swept) = (root, anchor);
        for _ in 0..30 {
            let r = (empty + swept) * 0.5;
            if hob.bounds(z, r)?.is_some() { swept = r } else { empty = r }
        }
        // Avoid coincident seam vertices at zero backlash, inside the virtual tool nose allowance.
        swept + (anchor - swept) * 1e-4
    };
    if anchor - bottom <= step * 1e-6 {
        return Err(bad());
    }
    let mut radii: Vec<_> = (ROOT_BAND..=DEPTH).rev().map(at).collect();
    radii.extend((0..NOSE_STEPS).rev().map(|i| {
        let t = i as f64 / NOSE_STEPS as f64;
        bottom + (anchor - bottom) * t * t
    }));
    Ok(radii)
}

pub(super) fn wheel_section(l: &Layout, u: f64, backlash: f64) -> Result<Vec<[f64; 2]>, Invalid> {
    let hob = Hob::new(l)?;
    let re = l.reference.outer_distance;
    let m = l.spec.outer_module;
    let dw = l.reference.pitch_angle_deg[1].to_radians();
    let z = u * dw.cos();
    let delta_r = (u * dw.sin()).hypot(l.screw_offsets()[1]) - u * dw.sin();
    let radius = |h: f64| z * (dw + (h / re).atan()).tan() + delta_r;
    let root = radius(-1.25 * m);
    let tip = radius(m);
    if root <= 0.0 || tip <= root {
        return Err(bad());
    }
    let radii = if hob.offset != 0.0 {
        hypoid_radii(&hob, z, root, tip)?
    } else {
        (0..=DEPTH)
            .rev()
            .map(|j| root + (tip - root) * j as f64 / DEPTH as f64)
            .collect()
    };
    let mut grooves = Vec::with_capacity(radii.len());
    let mut cut_ended = false;
    for r in radii {
        let [mut lo, mut hi] = match hob.bounds(z, r)? {
            Some(v) if !cut_ended => v,
            Some(_) => return Err(bad()),
            None if hob.offset != 0.0 => return Err(bad()),
            None => {
                cut_ended = true;
                // Below the tip sweep, continue the last cut as a relieved
                // root. This is not part of the conjugate working flank.
                let Some(&(_, lo, hi)) = grooves.last() else {
                    return Err(bad());
                };
                grooves.push((r, lo, hi));
                continue;
            }
        };
        let wheel_phase = hob.pitch / 2.0;
        let inset = backlash / (4.0 * re * dw.sin());
        lo -= wheel_phase + inset;
        hi -= wheel_phase - inset;
        if !(lo < hi && hi - lo < hob.pitch - 1e-5) {
            return Err(bad());
        }
        grooves.push((r, lo, hi));
    }
    let mut outline = Vec::new();
    for tooth in 0..l.spec.teeth[1] {
        let mid = f64::from(tooth) * hob.pitch;
        let mut add = |r: f64, a: f64| {
            let (s, c) = (mid + a).sin_cos();
            outline.push([r * c, r * s]);
        };
        for &(r, lo, _) in &grooves {
            add(r, lo);
        }
        let &(floor, lo, hi) = grooves.last().unwrap();
        add(floor, (lo + hi) / 2.0);
        for &(r, _, hi) in grooves.iter().rev() {
            add(r, hi);
        }
        let (_, lo, hi) = grooves[0];
        add(tip, (hi + lo + hob.pitch) / 2.0);
    }
    Ok(outline)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nose_is_tangent_and_retains_root_clearance() {
        let l = Layout::solve(&json!({"family":"hypoid","axis_offset_mm":8})).unwrap();
        let h = Hob::new(&l).unwrap();
        let m = l.spec.outer_module;
        assert_eq!(h.half_at(h.tip), h.half[TABLE]);
        let head = h.outer_distance * (h.cutting_tip - h.delta).tan();
        assert!((head - 1.25 * m).abs() < 1e-10);
        assert!(h.half_at(h.cutting_tip) < 2e-8);
        let mut previous = h.half_at(h.tip);
        for j in 1..=16 {
            let p = h.tip + (h.cutting_tip - h.tip) * j as f64 / 16.0;
            let width = h.half_at(p);
            assert!(width.is_finite(), "non-finite nose width at {j}");
            assert!(width < previous, "nose width is not falling at {j}");
            previous = width;
        }
        let height_step = 1e-4 * m;
        let below = h.tip - (h.delta + ((h.tip_height - height_step) / h.outer_distance).atan());
        let above = (h.delta + ((h.tip_height + height_step) / h.outer_distance).atan()) - h.tip;
        let left = (h.half_at(h.tip) - h.half_at(h.tip - below)) / below;
        let right = (h.half_at(h.tip + above) - h.half_at(h.tip)) / above;
        assert!(
            (right - left).abs() <= 0.01 * left.abs(),
            "join slopes differ: left {left}, right {right}"
        );
    }

    #[test]
    fn coast_pitch_band_tracks_physical_master() {
        for offset in [8.0, -9.0] {
            let l = Layout::solve(&json!({"family":"hypoid","axis_offset_mm":offset})).unwrap();
            let mut hob = Hob::new(&l).unwrap();
            let rm = l.reference.outer_distance - l.spec.face_width / 2.0;
            let dw = l.reference.pitch_angle_deg[1].to_radians();
            let z = rm * dw.cos();
            let r = (rm * dw.sin()).hypot(l.screw_offsets()[1]);
            let extended = hob.bounds(z, r).unwrap().unwrap();
            hob.cutting_tip = hob.tip;
            let actual = hob.bounds(z, r).unwrap().unwrap();
            assert!(
                extended[0] <= actual[0] + 1e-5 && extended[1] >= actual[1] - 1e-5,
                "extended envelope does not contain physical master: {offset}, {extended:?}, {actual:?}"
            );
            let excess = [
                (actual[0] - extended[0]).to_degrees(),
                (extended[1] - actual[1]).to_degrees(),
            ];
            assert!(
                excess.iter().all(|v| v.is_finite() && *v < 0.15),
                "pitch-band excess at {offset}: {excess:?} deg"
            );
        }
    }

    #[test]
    fn wheel_space_contains_the_rotating_master_tooth_for_both_offsets() {
        for (offset, shaft_angle) in [(-9.0, 90.0), (8.0, 85.0)] {
            let l = Layout::solve(&json!({"family":"hypoid","axis_offset_mm":offset,
                "shaft_angle_deg":shaft_angle}))
            .unwrap();
            let h = Hob::new(&l).unwrap();
            let u = l.reference.outer_distance - l.spec.face_width / 2.0;
            let dw = l.reference.pitch_angle_deg[1].to_radians();
            let z = u * dw.cos();
            let section = wheel_section(&l, u, 0.15).unwrap();
            let levels = (section.len() / l.spec.teeth[1] as usize - 4) / 2;
            let mut checked = 0;
            for j in 1..levels {
                let [x, y] = section[j];
                let r = x.hypot(y);
                let lo = y.atan2(x) + h.pitch / 2.0;
                let other = section[2 * levels + 2 - j];
                let hi = other[1].atan2(other[0]) + h.pitch / 2.0;
                for k in 0..700 {
                    let t = -1.1 + 2.2 * (k as f64 + 0.37) / 700.0;
                    if let Some([a, b]) = h.at(z, r, t) {
                        assert!(
                            lo <= a + 1e-7 && hi >= b - 1e-7,
                            "missed tool: {offset}, {j}, {t}"
                        );
                        checked += 1;
                    }
                }
            }
            assert!(checked > 500);
        }
    }

    #[test]
    fn high_offset_root_follows_resolved_cutter_nose() {
        use super::super::{hypoid_blank, section_distances};

        let l = Layout::solve(&json!({"family":"hypoid","pinion_teeth":24,"wheel_teeth":96,
            "outer_module_mm":2,"shaft_angle_deg":90,"face_width_mm":30,"trace_angle_deg":25,
            "trace_radius_mm":95,"pressure_angle_deg":20,"axis_offset_mm":22,"backlash_mm":0.15}))
        .unwrap();
        let h = Hob::new(&l).unwrap();
        let blank = hypoid_blank(&l, 1).unwrap();
        let stations = section_distances(&l, 1, &blank).unwrap();
        let re = l.reference.outer_distance;
        let m = l.spec.outer_module;
        let dw = l.reference.pitch_angle_deg[1].to_radians();
        let teeth = l.spec.teeth[1] as usize;
        let mut stable_per_tooth = None;
        for backlash in [0.0, 0.15] {
            for &u in &stations {
                let z = u * dw.cos();
                let delta_r = (u * dw.sin()).hypot(l.screw_offsets()[1]) - u * dw.sin();
                let radius = |height: f64| z * (dw + (height / re).atan()).tan() + delta_r;
                let nominal_root = radius(-1.25 * m);
                let tip = radius(m);
                let radii = hypoid_radii(&h, z, nominal_root, tip).unwrap();
                let bottom = radii.last().copied().unwrap();
                assert!(bottom > nominal_root, "fixture bottom did not move inside the nose allowance at {u}");
                assert!(h.bounds(z, nominal_root).unwrap().is_none(), "nominal bottom is cut at {u}");
                assert!(h.bounds(z, bottom).unwrap().is_some(), "resolved bottom is not cut at {u}");

                let section = wheel_section(&l, u, backlash).unwrap();
                assert_eq!(section.len() % teeth, 0);
                let per_tooth = section.len() / teeth;
                assert_eq!(per_tooth, 2 * radii.len() + 2);
                if let Some(previous) = stable_per_tooth {
                    assert_eq!(per_tooth, previous, "tooth closure reindexed at {u}");
                } else {
                    stable_per_tooth = Some(per_tooth);
                }
                let n = radii.len();
                let floor = section[n];
                assert!((floor[0].hypot(floor[1]) - bottom).abs() < 1e-9);
                assert!(floor[0].hypot(floor[1]) > nominal_root);

                let inset = backlash / (4.0 * re * dw.sin());
                for position in 0..=DEPTH - ROOT_BAND {
                    assert!(DEPTH - position >= ROOT_BAND);
                    let r = radii[position];
                    let expected = h.bounds(z, r).unwrap().unwrap();
                    let [x, y] = section[position];
                    let lo = y.atan2(x) + h.pitch / 2.0 + inset;
                    let other = section[2 * n - position];
                    let hi = other[1].atan2(other[0]) + h.pitch / 2.0 - inset;
                    assert!((lo - expected[0]).abs() < 1e-9, "lower mismatch at station {u}, level {position}");
                    assert!((hi - expected[1]).abs() < 1e-9, "upper mismatch at station {u}, level {position}");
                }

                let angle = |point: [f64; 2]| point[1].atan2(point[0]);
                let bottom_lo = angle(section[n - 1]);
                let bottom_hi = angle(section[n + 1]);
                assert!(bottom_lo < bottom_hi, "bottom boundaries coincide at {u}, backlash {backlash}");
                let above_lo = angle(section[n - 2]);
                let above_hi = angle(section[n + 2]);
                assert!(above_lo < bottom_lo, "lower nose boundary does not open at {u}, backlash {backlash}");
                assert!(above_hi > bottom_hi, "upper nose boundary does not open at {u}, backlash {backlash}");
                if backlash == 0.0 {
                    assert!(
                        bottom_hi - bottom_lo < 0.01 * h.pitch,
                        "zero-backlash bottom width {} at {u}",
                        bottom_hi - bottom_lo
                    );
                }
            }
        }
    }
}
