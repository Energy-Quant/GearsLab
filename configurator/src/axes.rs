//! Center distance from the supporting lines, not from finite CAD segments.

use serde_json::{Value, json};

use crate::spur::{Invalid, invalid, tr};

type Vec3 = [f64; 3];
pub type Matrix = [[f64; 4]; 3];
type Line = (Vec3, Vec3);

fn point(value: &Value) -> Option<Vec3> {
    let v = value.as_array()?;
    if v.len() != 3 {
        return None;
    }
    let p = [v[0].as_f64()?, v[1].as_f64()?, v[2].as_f64()?];
    p.iter().all(|c| c.is_finite()).then_some(p)
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm([x, y, z]: Vec3) -> f64 {
    x.hypot(y).hypot(z)
}

fn line(item: &Value) -> Option<(Vec3, Vec3)> {
    let (origin, direction) = match item["type"].as_str()? {
        "axis" => (&item["origin"], &item["direction"]),
        "face" if item["surface"]["type"] == "cylinder" => {
            (&item["surface"]["origin"], &item["surface"]["axis"])
        }
        "edge" if matches!(item["curve"].as_str(), Some("circle" | "arc")) => {
            (&item["center"], &item["axis"])
        }
        _ => return None,
    };
    let origin = point(origin)?;
    let direction = point(direction)?;
    let length = norm(direction);
    (length.is_finite() && length > 0.0).then(|| (origin, direction.map(|d| d / length)))
}

fn lines(selection: &Value) -> Result<[Line; 2], Invalid> {
    let fail = |message| invalid("selection", message);
    let Some([a, b]) = selection["items"].as_array().map(Vec::as_slice) else {
        return Err(fail(
            tr(
                "Выделите ровно две оси, цилиндрические грани или круглые кромки.",
                "Select exactly two axes, cylindrical faces, or circular edges.",
            ),
        ));
    };
    let (Some((p, u)), Some((q, v))) = (line(a), line(b)) else {
        return Err(fail(
            tr(
                "Нужны ось, цилиндрическая грань или круглая кромка; плоские грани и прямые рёбра не подходят.",
                "An axis, cylindrical face, or circular edge is needed; planar faces and straight edges do not qualify.",
            ),
        ));
    };
    Ok([(p, u), (q, v)])
}

fn perpendicular(a: Line, b: Line, angular_tol: f64) -> Result<(Vec3, f64), Invalid> {
    let fail = |message| invalid("selection", message);
    let [(p, u), (q, v)] = [a, b];
    if norm(cross(u, v)) > angular_tol {
        return Err(fail(
            tr(
                "Оси не параллельны. Для цилиндрической пары нужны две параллельные оси.",
                "The axes are not parallel. A cylindrical pair needs two parallel axes.",
            ),
        ));
    }
    let delta = std::array::from_fn(|i| q[i] - p[i]);
    let offset = cross(u, cross(delta, u));
    let center = norm(offset);
    if center <= 1e-6 {
        return Err(fail(tr(
            "Оси совпадают; межосевое расстояние равно нулю.",
            "The axes coincide; the center distance is zero.",
        )));
    }
    if !(12.0..=1000.0).contains(&center) {
        return Err(fail(
            tr(
                "Межосевое расстояние вне диапазона GearLab: 12–1000 мм.",
                "Center distance outside the GearLab range: 12–1000 mm.",
            ),
        ));
    }
    Ok((offset, center))
}

pub fn parallel_center(selection: &Value) -> Result<f64, Invalid> {
    let [a, b] = lines(selection)?;
    perpendicular(a, b, 1e-6).map(|(_, center)| center)
}

pub struct Binding {
    lines: [Line; 2],
    token: Value,
}

pub struct ParallelPlacement {
    origin: Vec3,
    x: Vec3,
    y: Vec3,
    z: Vec3,
    pub center: f64,
}

impl Binding {
    pub fn capture(selection: &Value, token: Value) -> Result<Self, Invalid> {
        Ok(Self {
            lines: lines(selection)?,
            token,
        })
    }

    pub fn encode(&self) -> String {
        json!({"token": self.token, "lines": self.lines}).to_string()
    }

    pub fn decode(text: &str) -> Result<Self, Invalid> {
        let fail = || {
            invalid(
                "axis_binding",
                tr("Привязка повреждена. Выберите оси заново.", "The binding is corrupted. Select the axes again."),
            )
        };
        let v: Value = serde_json::from_str(text).map_err(|_| fail())?;
        let Some([a, b]) = v["lines"].as_array().map(Vec::as_slice) else {
            return Err(fail());
        };
        let decode_line = |v: &Value| {
            let p = point(v.get(0)?)?;
            let u = point(v.get(1)?)?;
            let length = norm(u);
            (length.is_finite() && length > 0.0).then(|| (p, u.map(|d| d / length)))
        };
        let token = &v["token"];
        if !token["document_id"].is_string() || !token["revision"].is_string() {
            return Err(fail());
        }
        Ok(Self {
            lines: [
                decode_line(a).ok_or_else(fail)?,
                decode_line(b).ok_or_else(fail)?,
            ],
            token: token.clone(),
        })
    }

    pub fn check_revision(&self, actual: &Value) -> Result<(), Invalid> {
        if self.token != *actual {
            return Err(invalid(
                "axis_binding",
                tr(
                    "Документ изменился после выбора осей. Закройте форму и выполните привязку заново.",
                    "The document changed after the axes were selected. Close the form and rebind.",
                ),
            ));
        }
        Ok(())
    }

    pub fn parallel(&self) -> Result<ParallelPlacement, Invalid> {
        let [a, b] = self.lines;
        let (offset, center) = perpendicular(a, b, 1e-8)?;
        let (origin, z) = a;
        let x = offset.map(|d| d / center);
        let y = cross(z, x);
        Ok(ParallelPlacement {
            origin,
            x,
            y,
            z,
            center,
        })
    }
}

impl ParallelPlacement {
    pub fn matrices(&self, wheel_phase: f64) -> [Matrix; 2] {
        let (sin, cos) = wheel_phase.sin_cos();
        let rows = |moved| {
            std::array::from_fn(|i| {
                let (x, y, origin) = if moved {
                    (
                        self.x[i] * cos + self.y[i] * sin,
                        self.y[i] * cos - self.x[i] * sin,
                        self.origin[i] + self.center * self.x[i],
                    )
                } else {
                    (self.x[i], self.y[i], self.origin[i])
                };
                [x, y, self.z[i], origin]
            })
        };
        [rows(false), rows(true)]
    }
}

pub fn transform_matches(matrix: Matrix, reply: &Value) -> bool {
    (0..3).all(|i| {
        (0..4).all(|j| {
            reply[j][i].as_f64().is_some_and(|actual| {
                (actual - matrix[i][j]).abs() <= if j == 3 { 1e-6 } else { 1e-8 }
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{i18n::Lang, spur::with_lang};
    use serde_json::json;

    #[test]
    fn english_axis_errors_preserve_selection_and_binding_contract() {
        let selection = json!({"items":[
            {"type":"axis","origin":[0,0,0],"direction":[0,0,1]},
            {"type":"axis","origin":[72,0,0],"direction":[0,0,1]}
        ]});
        let token = json!({"document_id":"fixture","revision":"7"});
        let capture = || Binding::capture(&selection, token.clone()).unwrap().encode();
        assert_eq!(with_lang(Lang::Ru, capture), with_lang(Lang::En, capture));
        with_lang(Lang::En, || {
            assert_eq!(parallel_center(&selection).unwrap(), 72.0);
            let count = parallel_center(&json!({"items":[]})).unwrap_err();
            assert_eq!(count.field, "selection");
            assert!(count.message.starts_with("Select exactly two axes"));
            let stale = Binding::decode(&capture())
                .unwrap()
                .check_revision(&json!({"document_id":"fixture","revision":"8"}))
                .unwrap_err();
            assert_eq!(stale.field, "axis_binding");
            assert!(stale.message.ends_with("Close the form and rebind."));
        });
    }

    #[test]
    fn center_uses_perpendicular_world_offset_not_origin_to_origin() {
        let result = parallel_center(&json!({"items":[
            {"type":"axis","origin":[20,30,40],"direction":[1.2,1.6,0]},
            {"type":"edge","curve":"circle","center":[12,186,40],"axis":[-3,-4,0]}
        ]}))
        .unwrap();
        assert!((result - 100.0).abs() < 1e-9);
    }

    #[test]
    fn incompatible_geometry_is_rejected() {
        let axis = json!({"type":"axis","origin":[0,0,0],"direction":[0,0,1]});
        for bad in [
            json!({"type":"axis","origin":[0,0,72],"direction":[0,0,1]}),
            json!({"type":"axis","origin":[72,0,0],"direction":[1,0,1]}),
            json!({"type":"face","surface":{"type":"plane"}}),
        ] {
            assert!(parallel_center(&json!({"items":[axis,bad]})).is_err());
        }
        assert!(parallel_center(&json!({"items":[axis]})).is_err());
    }

    #[test]
    fn binding_preserves_tilt_common_end_plane_and_wheel_phase() {
        let selection = json!({"items":[
            {"type":"axis","origin":[10,20,30],"direction":[0,0.6,0.8]},
            {"type":"face","surface":{"type":"cylinder","origin":[82,23,34],"axis":[0,-0.6,-0.8]}}
        ]});
        let token = json!({"document_id":"test","revision":"0123456789abcdef0123456789abcdef:42"});
        let bound = Binding::capture(&selection, token.clone()).unwrap();
        let bound = Binding::decode(&bound.encode()).unwrap();
        assert!(bound.check_revision(&token).is_ok());
        assert!(
            bound
                .check_revision(
                    &json!({"document_id":"test","revision":"0123456789abcdef0123456789abcdef:43"})
                )
                .is_err()
        );
        let [a, b] = bound
            .parallel()
            .unwrap()
            .matrices(std::f64::consts::FRAC_PI_2);
        let expected = [
            [
                [1.0, 0.0, 0.0, 10.0],
                [0.0, 0.8, 0.6, 20.0],
                [0.0, -0.6, 0.8, 30.0],
            ],
            [
                [0.0, -1.0, 0.0, 82.0],
                [0.8, 0.0, 0.6, 20.0],
                [-0.6, 0.0, 0.8, 30.0],
            ],
        ];
        for (got, expected) in [a, b]
            .iter()
            .flatten()
            .flatten()
            .zip(expected.iter().flatten().flatten())
        {
            assert!((got - expected).abs() < 1e-9);
        }
    }
}
