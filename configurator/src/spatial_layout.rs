//! Installation studies, not generated flanks. In particular, offset hypoid axes
//! do not turn reference frusta into the actual pitch surfaces of a hypoid pair.
use crate::{
    Invalid, PluginError, bevel, host, invalid, move_placed_occurrence, preview, reference,
};
use serde_json::{Value, json};
use std::f64::consts::TAU;

#[derive(Clone, Copy, PartialEq)]
enum Family {
    Oblique,
    Circular,
    Hypoid,
}

pub(super) struct Layout {
    family: Family,
    spec: bevel::Input,
    reference: bevel::Reference,
    beta: f64,
    radius: f64,
    offset: f64,
}

impl Layout {
    pub fn solve(v: &Value) -> Result<Self, Invalid> {
        let family = match v.get("family").map_or(Some("circular"), Value::as_str) {
            Some("oblique") => Family::Oblique,
            Some("circular") => Family::Circular,
            Some("hypoid") => Family::Hypoid,
            _ => return Err(invalid("family", "Неизвестная компоновка.")),
        };
        let spec = reference::bevel_input(v)?;
        let reference = bevel::solve(spec)?;
        let beta = reference::number(v, "trace_angle_deg", 30.)?;
        if !(5.0..=45.).contains(&beta.abs()) {
            return Err(invalid(
                "trace_angle_deg",
                "Задайте угол от 5° до 45° по модулю; знак задаёт руку.",
            ));
        }
        let radius = if family == Family::Oblique {
            0.
        } else {
            reference::number(v, "trace_radius_mm", 80.)?
        };
        if family != Family::Oblique && !(2.0..=2000.).contains(&radius) {
            return Err(invalid(
                "trace_radius_mm",
                "Допустимый радиус линии на развёртке: 2–2000 мм.",
            ));
        }
        let offset = if family == Family::Hypoid {
            reference::number(v, "axis_offset_mm", 8.)?
        } else {
            0.
        };
        if family == Family::Hypoid && !(0.1..=100.).contains(&offset.abs()) {
            return Err(invalid(
                "axis_offset_mm",
                "Для скрещивающихся осей задайте ненулевое смещение 0,1–100 мм по модулю.",
            ));
        }
        let layout = Self {
            family,
            spec,
            reference,
            beta: beta.to_radians(),
            radius,
            offset,
        };
        for u in [
            layout.reference.outer_distance - spec.face_width,
            layout.reference.outer_distance,
        ] {
            layout.angle(u)?;
        }
        Ok(layout)
    }

    // Azimuth in the developed cone. The mean point is (Rm,0); the reference
    // tangent there is (cos beta, sin beta). Revolution angles divide by sin(delta).
    fn angle(&self, u: f64) -> Result<f64, Invalid> {
        let mean = self.reference.outer_distance - 0.5 * self.spec.face_width;
        let b = self.beta.abs();
        let arg = if self.family == Family::Oblique {
            mean * b.sin() / u
        } else {
            let cx = mean - self.radius * b.sin();
            let cy = self.radius * b.cos();
            let d = cx.hypot(cy);
            let c = (u * u + d * d - self.radius * self.radius) / (2. * u * d);
            if c.abs() >= 1. {
                return Err(invalid(
                    "trace_radius_mm",
                    "Дуга не покрывает всю ширину венца. Увеличьте радиус линии или уменьшите ширину.",
                ));
            }
            return Ok(self.beta.signum() * (cy.atan2(cx) - c.acos()));
        };
        if arg.abs() >= 1. {
            return Err(invalid(
                "trace_angle_deg",
                "Косая линия не достигает малого торца при таком угле и ширине.",
            ));
        }
        Ok(self.beta.signum() * (b - arg.asin()))
    }

    pub fn report(&self) -> (Value, String, String) {
        let (id, label) = match self.family {
            Family::Oblique => ("oblique_bevel_layout", "Тангенциальная коническая"),
            Family::Circular => ("spiral_bevel_layout", "Коническая с круговой линией"),
            Family::Hypoid => ("hypoid_layout", "Гипоидная"),
        };
        let spec = &self.spec;
        let hint = if self.family == Family::Hypoid {
            "Конусы обозначают габариты, не рабочие аксоиды. Смещение измеряется по общей нормали осей."
        } else {
            "Линии показаны на развёртке конуса, не изображают боковые поверхности зубьев."
        };
        (
            json!({"format":1,"type":id,"geometry_generated":false,"tooth_contact_validated":false,"rated":false,
            "input":{"teeth":spec.teeth,"outer_module_mm":spec.outer_module,"shaft_angle_deg":spec.shaft_angle_deg,"face_width_mm":spec.face_width,
            "trace_angle_deg":self.beta.to_degrees(),"trace_radius_mm":(self.family!=Family::Oblique).then_some(self.radius),"axis_offset_mm":self.offset},
            "envelope_diameters_mm":self.reference.outer_diameter,"tooth_ratio":self.reference.ratio,
            "geometry_meaning":"габариты и линии, не рабочие зубья",
            "method":"developed_cone_installation_guides_only_v1"}),
            format!("{label} · E = {:.2} мм", self.offset),
            hint.into(),
        )
    }

    pub fn draw(&self) -> Result<(), PluginError> {
        let heel = self.reference.outer_distance;
        let toe = heel - self.spec.face_width;
        for i in 0..2 {
            let name = ["Pinion", "Wheel"][i];
            let occ = preview::member(name)?;
            let (s, c) = self.reference.pitch_angle_deg[i].to_radians().sin_cos();
            let m = self.spec.outer_module;
            host(
                "solid.cone",
                json!({"base":[0.,0.,toe*c],"radius":toe*s,"top_radius":heel*s,"height":(heel-toe)*c,
                "operation":"new","body_name":format!("Layout {name} envelope")}),
            )?;
            host(
                "solid.cylinder",
                json!({"base":[0,0,0],"radius":m*0.4,"height":heel*c+m,"operation":"new","body_name":format!("Layout {name} axis")}),
            )?;
            let hand = if i == 0 { 1. } else { -1. };
            for j in 0..3 {
                let mut sections = Vec::new();
                for k in 0..5 {
                    let u = toe + (heel - toe) * f64::from(k) / 4.;
                    let r = u * s;
                    let phase =
                        TAU * f64::from(j) / 3. + hand * self.angle(u).map_err(crate::field)? / s;
                    let half = 0.22 * m / r;
                    let polygon = [
                        (-half, r),
                        (half, r),
                        (half, r + 0.28 * m),
                        (-half, r + 0.28 * m),
                    ]
                    .map(|(h, d)| [d * (phase + h).cos(), d * (phase + h).sin()]);
                    let sk = format!("Layout {name} trace {j} station {k}");
                    preview::section(&sk, u * c, &polygon, &[])?;
                    sections.push(json!({"sketch":sk}));
                }
                host(
                    "solid.loft",
                    json!({"sections":sections,"operation":"new","body_name":format!("Layout {name} trace {j}")}),
                )?;
            }
            host("component.activate", json!({"component":0}))?;
            if i == 1 {
                let mut m = bevel::wheel_pose(self.spec.shaft_angle_deg, self.spec.teeth[1]);
                m[1][3] = self.offset;
                move_placed_occurrence(occ, m)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn developed_traces_have_the_requested_mean_tangent_and_hand() {
        for family in ["oblique", "circular", "hypoid"] {
            for beta in [-30., 30.] {
                let s = Layout::solve(
                    &json!({"family":family,"trace_angle_deg":beta,"axis_offset_mm":-8}),
                )
                .unwrap();
                let r = s.reference.outer_distance - 0.5 * s.spec.face_width;
                assert!(s.angle(r).unwrap().abs() < 1e-12);
                let h = r * 1e-5;
                let slope = r * (s.angle(r + h).unwrap() - s.angle(r - h).unwrap()) / (2. * h);
                assert!((slope.atan().to_degrees() - beta).abs() < 1e-6);
                assert_eq!(s.offset, if family == "hypoid" { -8. } else { 0. });
            }
        }
    }
}
