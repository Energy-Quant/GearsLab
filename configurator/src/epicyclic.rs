use crate::spur::{tr, trf};
use crate::{Gear, Input, Invalid, Layout, cylindrical::Section, invalid, reference, spur};
use serde_json::{Value, json};
use std::f64::consts::{PI, TAU};

type Point = [f64; 2];

fn dim(v: &Value, key: &'static str, default: f64, lo: f64, hi: f64) -> Result<f64, Invalid> {
    let x = reference::number(v, key, default)?;
    if (lo..=hi).contains(&x) {
        Ok(x)
    } else {
        Err(invalid(key, trf!("Допустимый диапазон: {lo}–{hi} мм.", "Allowed range: {lo}–{hi} mm.")))
    }
}

fn count(v: &Value, key: &'static str, default: u32, lo: u32, hi: u32) -> Result<u32, Invalid> {
    let n = reference::whole(v, key, default)?;
    if (lo..=hi).contains(&n) {
        Ok(n)
    } else {
        Err(invalid(key, trf!("Допустимый диапазон: {lo}–{hi}.", "Allowed range: {lo}–{hi}.")))
    }
}

fn polar(r: f64, a: f64) -> Point {
    [r * a.cos(), r * a.sin()]
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Teeth {
    Spur,
    Helical,
    Herringbone,
}

impl Teeth {
    fn label(self) -> &'static str {
        match self {
            Self::Spur => "spur",
            Self::Helical => "helical",
            Self::Herringbone => "herringbone",
        }
    }

    fn read(v: &Value) -> Result<(Self, f64), Invalid> {
        let kind = match v
            .get("planetary_tooth_type")
            .map_or(Some("spur"), Value::as_str)
        {
            Some("spur") => return Ok((Self::Spur, 0.0)),
            Some("helical") => Self::Helical,
            Some("herringbone") => Self::Herringbone,
            _ => {
                return Err(invalid(
                    "planetary_tooth_type",
                    tr(
                        "Выберите тип зубьев планетарной передачи.",
                        "Select the planetary transmission tooth type.",
                    ),
                ));
            }
        };
        let beta = reference::number(v, "helix_angle_deg", 20.0)?;
        if !(5.0..=35.0).contains(&beta) {
            return Err(invalid(
                "helix_angle_deg",
                tr("Допустимый угол наклона: 5–35°.", "Allowed helix angle: 5–35°."),
            ));
        }
        let signed = match v.get("pinion_hand").map_or(Some("right"), Value::as_str) {
            Some("right") => beta,
            Some("left") => -beta,
            _ => {
                return Err(invalid(
                    "pinion_hand",
                    tr(
                        "Выберите направление зубьев солнца.",
                        "Select the sun tooth hand.",
                    ),
                ));
            }
        };
        Ok((kind, signed.to_radians()))
    }
}

pub(super) struct Planetary {
    pub sun: Gear,
    pub planet: Gear,
    pub ring: Gear,
    pub teeth: Teeth,
    pub sun_beta: f64,
    pub alpha: f64,
    pub m: f64,
    module_t: f64,
    overlap: f64,
    pub w: f64,
    pub n: u32,
    pub a: f64,
    j: f64,
    pub ring_outer: f64,
    pub ring_outline: Vec<Point>,
    pub out: f64,
    pub rel: f64,
    neighbor: f64,
    contact: [f64; 2],
}

impl Planetary {
    fn solve(v: &Value) -> Result<Self, Invalid> {
        let zs = count(v, "sun_teeth", 24, 18, 45)?;
        let zp = count(v, "planet_teeth", 24, 18, 45)?;
        let n = count(v, "planet_count", 3, 2, 5)?;
        let m = dim(v, "module_mm", 2.0, 1.0, 5.0)?;
        let (teeth, sun_beta) = Teeth::read(v)?;
        let w = dim(v, "face_width_mm", 8.0, 2.0, crate::MAX_FACE_WIDTH_MM)?;
        let j = dim(v, "backlash_mm", 0.16, 0.02, 0.4_f64.min(0.2 * m))?;
        let module_t = m / sun_beta.cos();
        let mesh_width = if teeth == Teeth::Herringbone {
            w / 2.0
        } else {
            w
        };
        let overlap = mesh_width * sun_beta.sin().abs() / (PI * m);
        let zr = zs + 2 * zp;
        if !(zs + zr).is_multiple_of(n) {
            return Err(invalid(
                "planet_count",
                tr(
                    "Нельзя собрать равномерно: сумма зубьев солнца и короны не делится на число сателлитов.",
                    "For even planet spacing, choose a planet count that divides the sum of the sun and ring tooth counts.",
                ),
            ));
        }
        let alpha_n = 20_f64.to_radians();
        let alpha = if teeth == Teeth::Spur {
            alpha_n
        } else {
            (alpha_n.tan() / sun_beta.cos()).atan()
        };
        let input = Input {
            module: m,
            layout: Layout::Teeth(zs, zp),
            angle_deg: 20.0,
            addendum: 1.0,
            clearance: 0.25,
            width: w,
            backlash: j,
            torque: None,
        };
        let external = spur::solve_transverse(input, zs, zp, module_t, alpha, w, overlap)?;
        let a = external.center;
        let planet = external.wheel;
        let neighbor = 2.0 * (a * (PI / f64::from(n)).sin() - planet.tip);
        if neighbor <= 0.0 {
            return Err(invalid(
                "planet_count",
                tr(
                    "Окружности вершин соседних сателлитов касаются или пересекаются.",
                    "The tip circles of adjacent planets touch or intersect.",
                ),
            ));
        }
        let pitch = module_t * f64::from(zr) / 2.0;
        // Gear::half_angle describes the space cut into the internal ring, not its tooth.
        let ring = Gear {
            z: zr,
            pitch,
            base: pitch * alpha.cos(),
            tip: pitch - m,
            root: pitch + 1.25 * m,
            half_tooth: (PI * module_t + j) / (4.0 * pitch),
        };
        let roll = |r: f64, b: f64| ((r - b) * (r + b)).max(0.0).sqrt();
        let from = roll(ring.tip, ring.base) - a * alpha.sin();
        let to = roll(planet.tip, planet.base);
        if ring.tip <= ring.base
            || from <= roll(planet.root, planet.base)
            || to + a * alpha.sin() >= roll(ring.root, ring.base)
            || ring.half_angle(ring.root, alpha) <= 0.0
            || ring.half_angle(ring.tip, alpha) >= PI / f64::from(zr)
        {
            return Err(invalid(
                "planet_teeth",
                tr(
                    "Контакт выходит за рабочую эвольвенту внутренней пары либо контур короны заострён. Измените числа зубьев.",
                    "Contact leaves the working involute of the internal pair, or the ring outline is pointed. Change the tooth counts.",
                ),
            ));
        }
        let eps_internal = (to - from) / (PI * module_t * alpha.cos());
        if eps_internal <= 0.0 || eps_internal + overlap < 1.0 {
            return Err(invalid(
                "planet_teeth",
                tr(
                    "Недостаточное перекрытие внутреннего зацепления.",
                    "Insufficient contact ratio of the internal mesh.",
                ),
            ));
        }
        let out = f64::from(zs) / f64::from(zs + zr);
        let phase = if zp.is_multiple_of(2) {
            0.0
        } else {
            PI / f64::from(zr)
        };
        Ok(Self {
            sun: external.pinion,
            planet,
            ring,
            teeth,
            sun_beta,
            alpha,
            m,
            module_t,
            overlap,
            w,
            n,
            a,
            j,
            ring_outer: ring.root + 3.0 * m,
            ring_outline: ring_boundary(ring, alpha, phase, j * alpha.cos() / 4.0)?,
            out,
            rel: -f64::from(zs) / f64::from(zp) * (1.0 - out),
            neighbor,
            contact: [external.contact_ratio, eps_internal],
        })
    }

    pub fn station(&self, i: u32) -> (f64, f64, f64) {
        let theta = TAU * f64::from(i) / f64::from(self.n);
        let phase = (1.0 + f64::from(self.sun.z) / f64::from(self.planet.z)) * theta + PI
            - PI / f64::from(self.planet.z);
        (self.a * theta.cos(), self.a * theta.sin(), phase)
    }

    pub fn sections(&self, gear: Gear, is_sun: bool) -> [Option<Section>; 2] {
        let double = self.teeth == Teeth::Herringbone;
        let length = if double { self.w / 2.0 } else { self.w };
        let turn = length * self.sun_beta.tan() / gear.pitch * if is_sun { 1.0 } else { -1.0 };
        [
            Some(Section {
                start_mm: 0.0,
                length_mm: length,
                phase_rad: 0.0,
                turn_deg: turn.to_degrees(),
            }),
            double.then_some(Section {
                start_mm: length,
                length_mm: length,
                phase_rad: turn,
                turn_deg: -turn.to_degrees(),
            }),
        ]
    }
}

fn ring_boundary(g: Gear, alpha: f64, phase: f64, tol: f64) -> Result<Vec<Point>, Invalid> {
    let pitch = TAU / f64::from(g.z);
    let roll = |r: f64| ((r / g.base).powi(2) - 1.0).sqrt();
    let u0 = roll(g.tip);
    let du = roll(g.root) - u0;
    // For an involute parametrized by roll u, |P''(u)| = r(u).
    let flank = (du * (g.root / (8.0 * tol)).sqrt()).ceil().max(3.0) as u32;
    let root_half = g.half_angle(g.root, alpha);
    let tip_half = g.half_angle(g.tip, alpha);
    let arc = |r: f64, span: f64| (span / (2.0 * (1.0 - tol / r).acos())).ceil().max(2.0) as u32;
    let root_steps = arc(g.root, 2.0 * root_half);
    let tip_steps = arc(g.tip, pitch - 2.0 * tip_half);
    let size = g.z * (2 * flank + root_steps + tip_steps);
    if size > 4096 {
        return Err(invalid(
            "backlash_mm",
            tr(
                "Для указанного зазора эскиз короны превышает лимит CAD. Увеличьте зазор или уменьшите число зубьев.",
                "For this backlash the ring outline exceeds the CAD limit. Increase the backlash or reduce the tooth count.",
            ),
        ));
    }
    let mut pts = Vec::with_capacity(size as usize);
    for i in 0..g.z {
        let mid = phase + (f64::from(i) + 0.5) * pitch;
        for sign in [-1.0, 1.0] {
            for k in 0..=flank {
                let index = if sign < 0.0 { k } else { flank - k };
                let u = u0 + du * f64::from(index) / f64::from(flank);
                let r = g.base * u.hypot(1.0);
                pts.push(polar(r, mid + sign * g.half_angle(r, alpha)));
            }
            let (r, start, span, steps) = if sign < 0.0 {
                (g.root, mid - root_half, 2.0 * root_half, root_steps)
            } else {
                (g.tip, mid + tip_half, pitch - 2.0 * tip_half, tip_steps)
            };
            for k in 1..steps {
                pts.push(polar(r, start + span * f64::from(k) / f64::from(steps)));
            }
        }
    }
    Ok(pts)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct HousingProfile {
    pub contact: Point, // end of circular pin arc in the first half cell
    pub blend_mid: Point,
    pub root: Point, // tangency on concentric pocket
    pub blend_radius: f64,
    pub pocket_radius: f64,
}
impl HousingProfile {
    fn new(r: f64, pin: f64, limit: f64, n: u32) -> Result<Self, Invalid> {
        let ux = ((limit * limit - r * r - pin * pin) / (2. * r * pin)).clamp(-1., 1.);
        let uy = (1. - ux * ux).sqrt();
        let contact = [r + pin * ux, pin * uy];
        let d = PI / f64::from(n);
        let (sd, cd) = d.sin_cos();
        let b = r + pin;
        // |F|+f <= R+r preserves the wall; arg(F) < pi/N keeps the mirrored blends apart.
        let wall_cap = (b - limit) * (b + limit) / (2. * (b + r * ux + pin));
        let denominator = uy * cd - ux * sd;
        let pitch_cap = if denominator > 0. {
            0.75 * (r * sd / denominator - pin)
        } else {
            f64::INFINITY
        };
        let f = wall_cap.min(pitch_cap);
        if !f.is_finite() || f < 1e-4 {
            return Err(invalid(
                "stator_style",
                tr(
                    "Между цевками недостаточно места для плавного перехода. Уменьшите радиус цевки или число цевок.",
                    "Not enough room between the rollers for a smooth transition. Reduce the roller radius or count.",
                ),
            ));
        }
        let center = [contact[0] + f * ux, contact[1] + f * uy];
        let dist = center[0].hypot(center[1]);
        let vx = center[0] / dist;
        let vy = center[1] / dist;
        let pocket_radius = dist + f;
        let root = [pocket_radius * vx, pocket_radius * vy];
        // Bisect the smaller arc from -u to v on the blending circle.
        let norm = (vx - ux).hypot(vy - uy);
        let blend_mid = [
            center[0] + f * (vx - ux) / norm,
            center[1] + f * (vy - uy) / norm,
        ];
        Ok(Self {
            contact,
            blend_mid,
            root,
            blend_radius: f,
            pocket_radius,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Stator {
    Pins,
    Housing {
        limit: f64,
        outer: f64,
        profile: HousingProfile,
    },
}

pub(super) struct Cycloidal {
    pub stator: Stator,
    pub stator_wall: Option<f64>,
    pub n: u32,
    pub r: f64,
    pub e: f64,
    pub rr: f64,
    pub relief: f64,
    pub w: f64,
    pub output_circle: f64,
    pub pin: f64,
    pub bore: f64,
    pub output_count: u32,
    pub hole: f64,
    pub outline: Vec<Point>,
    pub out: f64,
    pub rel: f64,
    offset_factor: f64,
}

impl Cycloidal {
    fn solve(v: &Value) -> Result<Self, Invalid> {
        let housing = match v.get("stator_style").map_or(Some("pins"), Value::as_str) {
            Some("pins") => false,
            Some("housing") => true,
            _ => {
                return Err(invalid(
                    "stator_style",
                    tr(
                        "Выберите отдельные цевки или цельный корпус.",
                        "Select separate rollers or a solid housing.",
                    ),
                ));
            }
        };
        let n = count(v, "ring_pins", 12, 8, 24)?;
        let r = dim(v, "pin_circle_radius_mm", 35.0, 20.0, 80.0)?;
        let e = dim(v, "eccentricity_mm", 1.5, 0.5, 4.0)?;
        let rr = dim(v, "roller_radius_mm", 3.0, 1.5, 6.0)?;
        let relief = dim(v, "radial_relief_mm", 0.15, 0.05, 0.4)?;
        let w = dim(v, "face_width_mm", 8.0, 2.0, 25.0)?;
        let output_circle = dim(v, "output_circle_radius_mm", 16.0, 6.0, 60.0)?;
        let pin = dim(v, "output_pin_radius_mm", 3.0, 1.0, 6.0)?;
        let bore = dim(v, "bore_radius_mm", 6.0, 2.0, 20.0)?;
        let output_count = count(v, "output_pin_count", 6, 3, 8)?;
        let nn = f64::from(n);
        let h = nn * e;
        let rho = rr + relief;
        if h >= r {
            return Err(invalid(
                "eccentricity_mm",
                tr(
                    "Условие короткой эпитрохоиды: N·e < R.",
                    "Reduce eccentricity e or roller count N, or increase the roller pitch-circle radius R, so N·e < R.",
                ),
            ));
        }
        if rr >= r * (PI / nn).sin() {
            return Err(invalid("roller_radius_mm", tr("Соседние цевки пересекаются.", "Adjacent rollers intersect.")));
        }
        let a = r * r + nn * h * h;
        let b = r * h * (nn + 1.0);
        let c = r * r + h * h;
        let d = 2.0 * r * h;
        let curvature = |x: f64| (a - b * x) / (c - d * x).powf(1.5);
        let critical = ((3.0 * d * a - 2.0 * b * c) / (b * d)).clamp(-1.0, 1.0);
        let offset_factor = rho * curvature(critical).max(curvature(1.0)).max(curvature(-1.0));
        if offset_factor >= 1.0 || rho >= (r - e) * (r - h) / (r + h) {
            return Err(invalid(
                "roller_radius_mm",
                tr(
                    "Для данного эксцентриситета эквидистанта имеет особую точку или выходит за границу однозначного радиального профиля черновика.",
                    "For this eccentricity the equidistant has a singular point or leaves the bound of the single-valued radial draft profile.",
                ),
            ));
        }
        let hole = pin + e + relief;
        if output_circle + hole >= r - e - rho - relief / 2.0 || output_circle - hole <= bore {
            return Err(invalid(
                "output_circle_radius_mm",
                tr(
                    "Отверстия выходных пальцев не помещаются между отверстием эксцентрика и рабочим профилем.",
                    "The output-pin holes do not fit between the eccentric bore and the working profile.",
                ),
            ));
        }
        if hole >= output_circle * (PI / f64::from(output_count)).sin() {
            return Err(invalid(
                "output_pin_count",
                tr(
                    "Отверстия соседних выходных пальцев касаются или пересекаются.",
                    "The holes of adjacent output pins touch or intersect.",
                ),
            ));
        }
        if bore + e + 1.0 >= r - rr - 1.0 {
            return Err(invalid(
                "bore_radius_mm",
                tr(
                    "Фланец эксцентрика не помещается внутри неподвижного кольца.",
                    "The eccentric flange does not fit inside the fixed ring.",
                ),
            ));
        }
        let out = -1.0 / (nn - 1.0);
        let mut result = Self {
            stator: Stator::Pins,
            stator_wall: None,
            n,
            r,
            e,
            rr,
            relief,
            w,
            output_circle,
            pin,
            bore,
            output_count,
            hole,
            out,
            rel: out - 1.0,
            outline: Vec::new(),
            offset_factor,
        };
        result.outline = result.boundary()?;
        if housing {
            let wall = dim(v, "stator_wall_mm", 3.0, 1.0, 25.0)?;
            // A polygon vertex norm bounds every chord. Adding e bounds all input phases.
            let swept = result
                .outline
                .iter()
                .map(|[x, y]| x.hypot(*y))
                .fold(0.0, f64::max)
                + e;
            let inner = r.max(swept + relief / 2.0);
            // The cap leaves positive thickness where the ring joins the working lobes.
            if inner > r + 0.875 * rr {
                return Err(invalid(
                    "stator_style",
                    tr(
                        "Цельный корпус заходит в зону движения диска или не соединяется с выступами. Уменьшите эксцентриситет, увеличьте радиус цевки или выберите отдельные цевки.",
                        "The solid housing enters the disc travel zone or does not join the lobes. Reduce the eccentricity, increase the roller radius, or choose separate rollers.",
                    ),
                ));
            }
            result.stator = Stator::Housing {
                limit: inner,
                outer: r + rr + wall,
                profile: HousingProfile::new(r, rr, inner, n)?,
            };
            result.stator_wall = Some(wall);
        }
        Ok(result)
    }

    fn profile(&self, t: f64) -> Point {
        let nn = f64::from(self.n);
        let (s, c) = t.sin_cos();
        let (sn, cn) = (nn * t).sin_cos();
        let nx = self.r * c - nn * self.e * cn;
        let ny = self.r * s - nn * self.e * sn;
        let scale = (self.rr + self.relief) / nx.hypot(ny);
        [
            self.r * c - self.e * cn - scale * nx,
            self.r * s - self.e * sn - scale * ny,
        ]
    }

    fn boundary(&self) -> Result<Vec<Point>, Invalid> {
        let lobes = self.n - 1;
        let span = TAU / f64::from(lobes);
        let nn = f64::from(self.n);
        let h = nn * self.e;
        let mag = |v: f64, c: f64| ((self.r - v).powi(2) + 2.0 * self.r * v * (1.0 - c)).sqrt();
        let mut angles = Vec::new();
        let mut intervals: Vec<_> = (0..24)
            .rev()
            .map(|i| (span * f64::from(i) / 24.0, span * f64::from(i + 1) / 24.0))
            .collect();
        while let Some((a, b)) = intervals.pop() {
            // cos((N-1)t) is monotone on each initial interval. C'=iW; for
            // U=W/|W|, |U''| <= |W''|/|W| + 3(|W'|/|W|)^2.
            let ca = (f64::from(lobes) * a).cos();
            let cb = (f64::from(lobes) * b).cos();
            let lo = mag(h, ca.max(cb));
            let d1 = mag(nn * h, ca.min(cb));
            let d2 = mag(nn * nn * h, ca.min(cb));
            let m2 = d1 + (self.rr + self.relief) * (d2 / lo + 3.0 * (d1 / lo).powi(2));
            if m2 * (b - a).powi(2) / 8.0 <= self.relief / 2.0 {
                angles.push(a);
            } else {
                let mid = 0.5 * (a + b);
                intervals.extend([(mid, b), (a, mid)]);
            }
            if (angles.len() + intervals.len()) * lobes as usize > 2048 {
                return Err(invalid(
                    "radial_relief_mm",
                    tr(
                        "Для заданного облегчения нужно более 2048 отрезков контура — предел эскиза GearLab. Измените облегчение или эксцентриситет.",
                        "The given relief needs more than 2048 outline segments — the GearLab sketch limit. Change the relief or eccentricity.",
                    ),
                ));
            }
        }
        Ok((0..lobes)
            .flat_map(|i| {
                angles
                    .iter()
                    .map(move |t| self.profile(t + span * f64::from(i)))
            })
            .collect())
    }
}

pub(super) enum Stage {
    Planetary(Planetary),
    Cycloidal(Cycloidal),
}

impl Stage {
    pub fn solve(entry: &str, v: &Value) -> Result<Self, Invalid> {
        match entry {
            "planetary-draft" => Planetary::solve(v).map(Self::Planetary),
            "cycloidal-draft" => Cycloidal::solve(v).map(Self::Cycloidal),
            _ => Err(invalid(
                "entry",
                tr("Неизвестная схема передачи.", "Unknown transmission scheme."),
            )),
        }
    }

    pub fn summary(&self) -> (String, String) {
        match self {
            Self::Planetary(p) => (
                trf!("i={:.3} · zк={}", "i={:.3} · zr={}", 1.0 / p.out, p.ring.z),
                trf!(
                    "Корона неподвижна. Солнце → водило; выход сонаправлен входу. Радиус орбиты {:.2} мм, зазор между соседними сателлитами {:.2} мм. Без оценки прочности.",
                    "Ring is fixed. Sun → carrier; output co-rotates with input. Orbit radius {:.2} mm, clearance between adjacent planets {:.2} mm. No strength rating.",
                    p.a, p.neighbor
                ),
            ),
            Self::Cycloidal(p) => (
                trf!("i={} · {} выступов", "i={} · {} lobes", p.n - 1, p.n - 1),
                trf!(
                    "{} Эксцентрик → пальцевый выход; вращение обратное. Расчётный Ø отверстия под выходной палец {:.2} мм.{} Без оценки прочности.",
                    "{} Eccentric → pin output; rotation is reversed. Design Ø of the output-pin hole {:.2} mm.{} No strength rating.",
                    match p.stator {
                        Stator::Pins => tr("Отдельные цевки неподвижны.", "Separate rollers are fixed.").to_owned(),
                        Stator::Housing { .. } => tr("Цельный корпус неподвижен.", "The solid housing is fixed.").to_owned(),
                    },
                    2.0 * p.hole,
                    match p.stator {
                        Stator::Housing { outer, .. } =>
                            trf!(" Наружный Ø корпуса {:.2} мм.", " Housing outer Ø {:.2} mm.", 2.0 * outer),
                        Stator::Pins => String::new(),
                    }
                ),
            ),
        }
    }

    pub fn report(&self) -> Value {
        let mut report = match self {
            Self::Planetary(p) => json!({
                "type":"planetary_draft","fixed":"ring","input_member":"sun","output_member":"carrier",
                "input":{"sun_teeth":p.sun.z,"planet_teeth":p.planet.z,"planet_count":p.n,"module_mm":p.m,"face_width_mm":p.w,"backlash_mm":p.j,
                    "planetary_tooth_type":p.teeth.label(),"helix_angle_deg":p.sun_beta.abs().to_degrees(),
                    "pinion_hand":if p.teeth == Teeth::Spur { None } else if p.sun_beta > 0.0 { Some("right") } else { Some("left") }},
                "module_t_mm":p.module_t,"pressure_angle_t_deg":p.alpha.to_degrees(),"overlap_per_mesh":p.overlap,
                "ring_teeth":p.ring.z,"carrier_radius_mm":p.a,"neighbor_tip_clearance_mm":p.neighbor,
                "pitch_diameters_mm":[2.0*p.sun.pitch,2.0*p.planet.pitch,2.0*p.ring.pitch],
                "nominal_contact_ratio":{"sun_planet":p.contact[0],"planet_ring":p.contact[1]},
                "ring_profile_segments":p.ring_outline.len(),"output_per_input":p.out,"reduction":1.0/p.out,"planet_relative_per_input":p.rel
            }),
            Self::Cycloidal(p) => json!({
                "type":"cycloidal_draft","fixed":"stator","input_member":"eccentric","output_member":"pin_plate",
                "input":{"ring_pins":p.n,"pin_circle_radius_mm":p.r,"eccentricity_mm":p.e,"roller_radius_mm":p.rr,"radial_relief_mm":p.relief,"face_width_mm":p.w,"output_circle_radius_mm":p.output_circle,"output_pin_radius_mm":p.pin,"bore_radius_mm":p.bore,"output_pin_count":p.output_count,
                    "stator_style":match p.stator { Stator::Pins => "pins", Stator::Housing { .. } => "housing" },"stator_wall_mm":p.stator_wall},
                "stator_inner_radius_mm":match p.stator { Stator::Housing { profile, .. } => json!(profile.pocket_radius), Stator::Pins => Value::Null },
                "stator_transition_start_radius_mm":match p.stator { Stator::Housing { limit, .. } => json!(limit), Stator::Pins => Value::Null },
                "stator_blend_radius_mm":match p.stator { Stator::Housing { profile, .. } => json!(profile.blend_radius), Stator::Pins => Value::Null },
                "stator_outer_radius_mm":match p.stator { Stator::Housing { outer, .. } => json!(outer), Stator::Pins => Value::Null },
                "lobes":p.n-1,"output_hole_diameter_mm":2.0*p.hole,"curvature_offset_factor":p.offset_factor,
                "profile_segments":p.outline.len(),"profile_chord_error_limit_mm":p.relief/2.0,
                "output_per_input":p.out,"reduction":p.n-1,"disk_relative_per_input":p.rel
            }),
        };
        if let Some(input) = report["input"].as_object_mut() {
            if input.get("stator_wall_mm").is_some_and(Value::is_null) {
                input.remove("stator_wall_mm");
            }
        }
        if let Some(object) = report.as_object_mut() {
            for key in [
                "stator_inner_radius_mm",
                "stator_transition_start_radius_mm",
                "stator_blend_radius_mm",
                "stator_outer_radius_mm",
            ] {
                if object.get(key).is_some_and(Value::is_null) {
                    object.remove(key);
                }
            }
        }
        report["format"] = json!(1);
        report["status"] = json!("geometry_draft_not_rated");
        report["geometry_generated"] = json!(false);
        report["tooth_contact_validated"] = json!(false);
        report["rated"] = json!(false);
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spur_ignores_hidden_helix_controls_and_retains_legacy_dimensions() {
        let old = Planetary::solve(&json!({})).unwrap();
        let spur = Planetary::solve(&json!({"planetary_tooth_type":"spur",
            "helix_angle_deg":-40,"pinion_hand":"invalid"}))
        .unwrap();
        assert_eq!(
            (spur.sun.pitch, spur.planet.pitch, spur.ring.pitch),
            (24., 24., 72.)
        );
        assert_eq!(old.ring_outline, spur.ring_outline);
        assert_eq!(spur.overlap, 0.0);
        for (params, key) in [
            (
                json!({"planetary_tooth_type":"straight"}),
                "planetary_tooth_type",
            ),
            (
                json!({"planetary_tooth_type":"helical","helix_angle_deg":-5}),
                "helix_angle_deg",
            ),
            (
                json!({"planetary_tooth_type":"herringbone","pinion_hand":"same"}),
                "pinion_hand",
            ),
        ] {
            assert_eq!(Planetary::solve(&params).err().unwrap().field, key);
        }
    }

    #[test]
    fn equal_stations_satisfy_both_mesh_phases() {
        let p = Planetary::solve(&json!({"sun_teeth":25,"planet_teeth":23})).unwrap();
        let [zs, zp, zr] = [p.sun.z, p.planet.z, p.ring.z].map(f64::from);
        let ring_phase = PI / zr; // odd planets put a tooth on the positive X side of planet 1
        for i in 0..p.n {
            let (x, y, phase) = p.station(i);
            let a = y.atan2(x);
            let sum = (zs * a + zp * (a + PI - phase)) / TAU;
            let diff = (zr * (a - ring_phase) - zp * (a - phase)) / TAU;
            for t in [sum, diff] {
                assert!(((t - 0.5) - (t - 0.5).round()).abs() < 1e-9);
            }
        }
        assert!((p.out - 25.0 / 96.0).abs() < 1e-12);
        assert_eq!(
            Planetary::solve(&json!({"sun_teeth":25}))
                .err()
                .unwrap()
                .field,
            "planet_count"
        );
        assert_eq!(
            Planetary::solve(&json!({"sun_teeth":18,"planet_teeth":42,"planet_count":5}))
                .err()
                .unwrap()
                .field,
            "planet_count"
        );
    }

    #[test]
    fn tight_internal_mesh_refines_the_ring() {
        let make = |j| {
            Planetary::solve(
                &json!({"sun_teeth":20,"planet_teeth":22,"module_mm":5,"backlash_mm":j}),
            )
            .unwrap()
        };
        assert!(make(0.02).ring_outline.len() > make(0.3).ring_outline.len());
        assert!(Planetary::solve(&json!({"sun_teeth":18,"planet_teeth":18})).is_err());
    }

    #[test]
    fn disc_chords_clear_the_moving_pin() {
        let d = Cycloidal::solve(&json!({"pin_circle_radius_mm":60,"eccentricity_mm":3.5,"roller_radius_mm":2,"radial_relief_mm":0.05})).unwrap();
        let dist = |p: Point, a: Point, b: Point| {
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
            (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
        };
        for k in 0..=240 {
            let angle = TAU * f64::from(k) / 240.0;
            let d_world = angle * d.out;
            let (s, c) = (-d_world).sin_cos();
            let x = d.r - d.e * angle.cos();
            let y = -d.e * angle.sin();
            let pin = [c * x - s * y, s * x + c * y];
            let nearest = d
                .outline
                .iter()
                .zip(d.outline.iter().cycle().skip(1))
                .map(|(&a, &b)| dist(pin, a, b))
                .fold(f64::INFINITY, f64::min);
            assert!(nearest >= d.rr + d.relief / 2.0 - 1e-10);
        }
    }

    #[test]
    fn planetary_face_width_is_total_for_every_tooth_type() {
        for kind in ["spur", "helical", "herringbone"] {
            let solve = |w| Planetary::solve(&json!({"planetary_tooth_type":kind,"face_width_mm":w}));
            for width in [2.0, 25.0, 50.0, 160.0] {
                let p = solve(width).unwrap();
                let section = if kind == "herringbone" { width / 2.0 } else { width };
                assert_eq!(p.w, width);
                assert!((p.overlap - section * p.sun_beta.sin().abs() / (2.0 * PI)).abs() < 1e-12);
                for (g, sun) in [(p.sun, true), (p.planet, false), (p.ring, false)] {
                    let [first, second] = p.sections(g, sun);
                    let first = first.unwrap();
                    assert_eq!(first.length_mm, section);
                    if kind == "herringbone" {
                        let b = second.unwrap();
                        assert_eq!((b.start_mm, b.length_mm, b.turn_deg), (section, section, -first.turn_deg));
                    } else { assert!(second.is_none()); }
                }
            }
            for width in [1.99, 160.01] {assert_eq!(solve(width).err().unwrap().field, "face_width_mm");}
        }
    }

    #[test]
    fn stator_defaults_to_pins_and_ignores_wall() {
        let plain = Cycloidal::solve(&json!({})).unwrap();
        let stale = Cycloidal::solve(&json!({"stator_wall_mm":99})).unwrap();
        assert_eq!(plain.stator, Stator::Pins);
        assert_eq!(plain.outline, stale.outline);
        assert_eq!(plain.stator_wall, None);
    }

    #[test]
    fn housing_consumes_wall_without_changing_the_disk() {
        let pins =
            Cycloidal::solve(&json!({"pin_circle_radius_mm":45,"eccentricity_mm":2})).unwrap();
        let housing = Cycloidal::solve(&json!({"stator_style":"housing","pin_circle_radius_mm":45,"eccentricity_mm":2,"stator_wall_mm":5})).unwrap();
        let Stator::Housing { limit, outer, .. } = housing.stator else {
            panic!("expected housing");
        };
        assert!((limit - 45.925).abs() < 0.01, "limit={limit}");
        assert!((outer - 53.0).abs() < 1e-12, "outer={outer}");
        assert_eq!(housing.stator_wall, Some(5.0));
        assert_eq!(pins.outline, housing.outline);
        let thinner = Cycloidal::solve(&json!({"stator_style":"housing","pin_circle_radius_mm":45,"eccentricity_mm":2,"stator_wall_mm":2})).unwrap();
        assert_eq!(thinner.outline, housing.outline);
    }

    #[test]
    fn housing_rejects_swept_high_eccentricity_profiles() {
        let params = json!({"pin_circle_radius_mm":60,"eccentricity_mm":3.5,"roller_radius_mm":2,"radial_relief_mm":0.05});
        assert_eq!(Cycloidal::solve(&params).unwrap().stator, Stator::Pins);
        let mut housing = params.clone();
        housing["stator_style"] = json!("housing");
        let error = Cycloidal::solve(&housing).err().unwrap();
        assert_eq!(error.field, "stator_style");
    }

    #[test]
    fn housing_profile_caps_wall_and_pitch() {
        let spread = HousingProfile::new(35.0, 3.0, 35.0, 12).unwrap();
        assert!(
            (spread.pocket_radius - 38.0).abs() < 1e-9,
            "pocket={}",
            spread.pocket_radius
        );
        assert!(
            (spread.blend_radius - 2.7721518987341773).abs() < 1e-9,
            "f={}",
            spread.blend_radius
        );
        let packed = HousingProfile::new(32.0, 4.0, 32.0, 24).unwrap();
        assert!(
            packed.pocket_radius < 36.0,
            "pocket={}",
            packed.pocket_radius
        );
        assert!(
            packed.blend_radius < 2.7721518987341773,
            "f={}",
            packed.blend_radius
        );
        for (profile, r, pin, limit, n) in
            [(spread, 35.0, 3.0, 35.0, 12), (packed, 32.0, 4.0, 32.0, 24)]
        {
            let contact = profile.contact[0].hypot(profile.contact[1]);
            assert!((contact - limit).abs() < 1e-9, "contact={contact}");
            let root = profile.root[0].hypot(profile.root[1]);
            assert!(root <= r + pin + 1e-9, "root={root}");
            assert!((root - profile.pocket_radius).abs() < 1e-9);
            let root_angle = profile.root[1].atan2(profile.root[0]);
            assert!(root_angle < PI / f64::from(n), "angle={root_angle}");
            assert!(profile.blend_radius > 0.0);
        }
    }

    #[test]
    fn disc_rejects_degenerate_profiles_and_overlapping_holes() {
        assert_eq!(
            Cycloidal::solve(&json!({"eccentricity_mm":3}))
                .err()
                .unwrap()
                .field,
            "eccentricity_mm"
        );
        assert_eq!(
            Cycloidal::solve(&json!({"output_circle_radius_mm":7}))
                .err()
                .unwrap()
                .field,
            "output_circle_radius_mm"
        );
        assert_eq!(
            Cycloidal::solve(&json!({"output_pin_radius_mm":5.8,"output_pin_count":8}))
                .err()
                .unwrap()
                .field,
            "output_pin_count"
        );
        let d = Cycloidal::solve(&json!({})).unwrap();
        assert!((d.hole - 4.65).abs() < 1e-12 && (d.out + 1.0 / 11.0).abs() < 1e-12);
    }
}
