use crate::{
    PluginError, Progress, field, host, invalid, make_motion_link, move_placed_occurrence, preview,
    reference, za,
};
use serde_json::{Value, json};
use std::f64::consts::{FRAC_PI_2, TAU};

fn new_member(name: &str) -> Result<u64, PluginError> {
    host(
        "component.create",
        json!({"name":name,"parent":0,"activate":true,"grounded":false}),
    )?["occurrence"]
        .as_u64()
        .ok_or_else(|| PluginError::Trap(format!("{name} has no occurrence")))
}

fn build_wheel(
    sections: &[za::WheelSection],
    shoulder_radius: f64,
    face_width: f64,
    blank_width: f64,
    outer_radius: f64,
) -> Result<u64, PluginError> {
    let id = new_member("Wheel")?;
    let mut profiles = Vec::new();
    for (i, section) in sections.iter().enumerate() {
        let sketch = format!("Wheel envelope section {}", i + 1);
        host(
            "sketch.create",
            json!({"plane":"XY","offset":section.axial,"name":sketch}),
        )?;
        host(
            "sketch.line",
            json!({"points":section.outline,"closed":true,"connect":false}),
        )?;
        host("sketch.finish", json!({}))?;
        profiles.push(json!({"sketch":sketch}));
    }
    host(
        "solid.loft",
        json!({"sections":profiles,"operation":"new","name":"ZA wheel envelope loft","body_name":"Wheel"}),
    )?;
    // A smooth loft can bulge past a clipped end station. Enforce the selected
    // blank OD on the actual solid. Clear the ends axially to keep both planes.
    if sections.iter().any(|s| s.tip_radius >= outer_radius) {
        host(
            "solid.cylinder",
            json!({"radius":outer_radius,"height":face_width+2.0,"base":[0,0,-face_width/2.0-1.0],
                   "name":"ZA wheel outside diameter","operation":"intersect","targets":["Wheel"]}),
        )?;
    }
    // Blank beyond the toothed band: plain shoulders at the wheel root diameter. They carry
    // no teeth, and r_f2 = a - r_a1 - c keeps them clear of the worm at every axial offset.
    let shoulder = (blank_width - face_width) / 2.0;
    if shoulder > 1e-6 {
        for (name, z) in [
            ("ZA wheel blank shoulder 1", -blank_width / 2.0),
            ("ZA wheel blank shoulder 2", face_width / 2.0),
        ] {
            host(
                "solid.cylinder",
                json!({"radius":shoulder_radius,"height":shoulder,"base":[0.0,0.0,z],"name":name,"operation":"join","targets":["Wheel"]}),
            )?;
        }
    }
    Ok(id)
}

pub(super) struct Prepared {
    length: f64,
    cutter: za::Cutter,
    starts: u32,
    teeth: u32,
    twist: f64,
    profile: Vec<[f64; 2]>,
    sections: Option<Vec<za::WheelSection>>,
    wheel_root: f64,
    face_width: f64,
    blank_width: f64,
}

/// Pure CAD preparation shared by form validation and execution. No host writes happen here.
pub(super) fn prepare(v: &Value, report: &mut Value, pair: bool) -> Result<Prepared, PluginError> {
    let length = reference::number(v, "worm_length_mm", 25.0).map_err(field)?;
    if !(5.0..=1000.0).contains(&length) {
        return Err(field(invalid(
            "worm_length_mm",
            "Допустимая длина нарезки для 3D: 5–1000 мм (общая граница черновика CAD); дополнительно действует предел четырёх ходов.",
        )));
    }
    let axial_pressure_angle =
        reference::number(v, "axial_pressure_angle_deg", 20.0).map_err(field)?;
    if !(14.5..=25.0).contains(&axial_pressure_angle) {
        return Err(field(invalid(
            "axial_pressure_angle_deg",
            "Допустимый осевой угол профиля: 14,5–25°.",
        )));
    }
    let diameters = |key: &str, i: usize| report[key][i].as_f64().unwrap() / 2.0;
    let pitch_radius = diameters("reference_diameters_mm", 0);
    let root = diameters("root_diameters_mm", 0);
    let wheel_root = diameters("root_diameters_mm", 1);
    let tip = report["worm_tip_diameter_mm"].as_f64().unwrap() / 2.0;
    let cutter = za::Cutter {
        pitch_radius,
        axial_pitch: report["axial_pitch_mm"].as_f64().unwrap(),
        lead_per_radian: report["lead_mm"].as_f64().unwrap() / TAU,
        center: report["center_mm"].as_f64().unwrap(),
        wheel_per_worm: 1.0 / report["ratio"].as_f64().unwrap(),
        axial_pressure_angle_deg: axial_pressure_angle,
        hob_half_width_extra: 0.0,
    };
    let starts = report["input"]["starts"].as_u64().unwrap() as u32;
    if !(1..=4).contains(&starts) {
        return Err(field(invalid(
            "starts",
            "3D-построение ограничено четырьмя заходами червяка; это не ограничение справочного расчёта.",
        )));
    }
    let points = cutter
        .transverse_outline(starts, root, tip)
        .ok_or_else(|| {
            field(invalid(
                "axial_pressure_angle_deg",
                "Выбранный угол не оставляет положительной толщины вершины или впадины.",
            ))
        })?;
    let twist = (length / cutter.lead_per_radian).to_degrees();
    if twist > 1440.0 {
        return Err(field(invalid(
            "worm_length_mm",
            format!(
                "Для черновика выберите длину не более четырёх ходов червяка ({:.1} мм); это ограничение CAD, не справочного расчёта.",
                (4.0 * TAU * cutter.lead_per_radian * 10.0).floor() / 10.0
            ),
        )));
    }
    let teeth = report["input"]["wheel_teeth"].as_u64().unwrap() as u32;
    let width = if pair {
        let width = reference::number(v, "wheel_face_width_mm", 8.0).map_err(field)?;
        if !(1.0..=1000.0).contains(&width) {
            return Err(field(invalid(
                "wheel_face_width_mm",
                "Допустимая ширина зубчатого венца: 1–1000 мм (общая граница черновика CAD); фактический предел задаёт огибающая.",
            )));
        }
        Some(width)
    } else {
        None
    };
    report["type"] = json!(if pair {
        "cylindrical_worm_za_pair"
    } else {
        "cylindrical_worm_za_draft"
    });
    report["input"]["worm_length_mm"] = json!(length);
    let mut sections = None;
    let mut blank_width = 0.0;
    if let Some(width) = width {
        // 0 (the host default of an optional number) means a blank exactly as wide as the teeth.
        let blank = reference::number(v, "wheel_blank_width_mm", 0.0).map_err(field)?;
        if !(blank == 0.0 || (width..=1000.0).contains(&blank)) {
            return Err(field(invalid(
                "wheel_blank_width_mm",
                format!(
                    "Ширина заготовки: 0 (как у зубчатого венца) либо от ширины венца {width} мм до 1000 мм (общая граница черновика CAD)."
                ),
            )));
        }
        blank_width = if blank == 0.0 { width } else { blank };
        let m = report["input"]["axial_module_mm"].as_f64().unwrap();
        let allowance = 0.08 * m;
        let hob = za::Cutter {
            hob_half_width_extra: allowance,
            ..cutter
        };
        // GOST 19650-97, table 2, item 18: d_ae2 <= d_a2 + 6m/(z1 + 2) for ZA worms. The upper
        // limit is the blank's outer cylinder; zero wheel shift keeps d_a2 the throat diameter.
        let throat_diameter = report["wheel_throat_diameter_mm"].as_f64().unwrap();
        let outer_diameter = throat_diameter + 6.0 * m / (f64::from(starts) + 2.0);
        let gost = report["input"]["worm_depth_system"].as_str() == Some("gost");
        let profiles = hob
            .wheel_sections(teeth, width, length, root, wheel_root, outer_diameter / 2.0)
            .map_err(|mut error| {
                if error.field == "wheel_face_width_mm" {
                    let max = hob.max_face_width(teeth, root, wheel_root, outer_diameter / 2.0);
                    report["wheel_max_face_width_mm"] = json!(max);
                    error.message = if max > 0.0 {
                        format!(
                            "На ширине {width} мм огибающая не даёт гладкой рабочей ветви. Расчётный предел ширины венца по сечениям — около {max} мм без учёта длины червяка. Для более широкого корпуса задайте ширину заготовки."
                        )
                    } else {
                        "Огибающая не даёт гладкой рабочей ветви даже на узком венце. Измените геометрию червяка.".into()
                    };
                }
                field(error)
            })?;
        report["input"]["wheel_face_width_mm"] = json!(width);
        report["input"]["wheel_blank_width_mm"] = json!(blank);
        report["wheel_blank_width_mm"] = json!(blank_width);
        report["wheel_outer_diameter_mm"] = json!(outer_diameter);
        report["wheel_outer_diameter_basis"] = json!(if gost {
            "gost_19650_97_table2_item18_upper_limit_za_k2"
        } else {
            "selected_blank_trim_gost_19650_formula_not_a_khk_norm"
        });
        report["wheel_blank_shoulder_diameter_mm"] = json!(2.0 * wheel_root);
        report["hob_axial_allowance_per_flank_mm"] = json!(allowance);
        report["wheel_sections"] = json!(profiles
            .iter()
            .map(|s| {
                json!({"axial_mm":s.axial,"tip_radius_mm":s.tip_radius,"active_root_radius_mm":s.active_root_radius,"max_contact_axial_mm":s.max_contact_axial})
            })
            .collect::<Vec<_>>());
        report["motion_ratio"] = json!(cutter.wheel_per_worm);
        sections = Some(profiles);
    }
    let mut samples = Vec::new();
    if !pair {
        for side in [-1.0, 1.0] {
            for r in [root, pitch_radius, tip] {
                for theta in [FRAC_PI_2 - 0.1, FRAC_PI_2, FRAC_PI_2 + 0.1] {
                    if let Some(p) = cutter.contact(r, theta, side) {
                        samples.push(json!({"side": side, "worm_radius_mm": r, "worm_azimuth_rad": theta,"wheel_point_mm": p.wheel_point, "worm_roll_rad": p.worm_roll_rad}));
                    }
                }
            }
        }
    }
    report["profile_method"] = json!("za_right_hand_archimedean_v1");
    report["wheel_geometry_generated"] = json!(false);
    if pair {
        report["tooth_contact_validated"] = json!(false);
    }
    report["preview"] = json!(false);
    report["input"]["axial_pressure_angle_deg"] = json!(cutter.axial_pressure_angle_deg);
    if !pair {
        report["wheel_envelope"] = json!({"status":"untrimmed_local_samples","wheel_axis_world":[1,0,0],"worm_axis_world":[0,0,1],"wheel_origin_world_mm":[0.0,cutter.center,0.0],"points_in_wheel_frame":true,"samples":samples});
    }
    // At z=0 the tooth is centered on +Y. Rotate the starting section back to z=-L/2.
    let (s, c) = (-length / (2.0 * cutter.lead_per_radian)).sin_cos();
    let profile = points
        .into_iter()
        .map(|[x, y]| [c * x - s * y, s * x + c * y])
        .collect();
    Ok(Prepared {
        length,
        cutter,
        starts,
        teeth,
        twist,
        profile,
        sections,
        wheel_root,
        face_width: width.unwrap_or(0.0),
        blank_width,
    })
}

pub(super) fn run(v: &Value, mut report: Value, pair: bool) -> Result<String, PluginError> {
    let attached = crate::workflow::attached(v);
    if attached && !pair {
        return Err(field(invalid(
            "build_mode",
            "Отдельный червяк не является передачей: установка на валы доступна только для пары.",
        )));
    }
    let parts = crate::workflow::parts(v);
    let prepared = prepare(v, &mut report, pair)?;
    let is_preview = preview::active()?;
    crate::workflow::guard(v, &["Worm ZA", "Worm", "Wheel"], is_preview)?;
    let Prepared {
        length,
        cutter,
        starts,
        teeth,
        twist,
        profile,
        sections,
        wheel_root,
        face_width,
        blank_width,
    } = prepared;
    let worm_shaft = ([0.0; 3], [0.0, 0.0, 1.0]);
    let wheel_shaft = ([0.0, cutter.center, 0.0], [1.0, 0.0, 0.0]);
    let att = if attached {
        Some(crate::attachment::prepare(
            v,
            &[
                crate::attachment::Shaft {
                    point: worm_shaft.0,
                    axis: worm_shaft.1,
                },
                crate::attachment::Shaft {
                    point: wheel_shaft.0,
                    axis: wheel_shaft.1,
                },
            ],
        )?)
    } else {
        None
    };
    if let Some(mode) = v.get("build_mode") {
        report["input"]["build_mode"] = mode.clone();
        report["build_mode"] = mode.clone();
    }
    let mut progress = Progress::new(if pair { 4 } else { 2 }, "червяк");
    let worm_occurrence = if pair {
        Some(new_member("Worm")?)
    } else {
        None
    };
    let z = -length / 2.0;
    host(
        "sketch.create",
        json!({"plane":"XY","offset":z,"name":"ZA transverse section"}),
    )?;
    host(
        "sketch.line",
        json!({"points":profile,"closed":true,"connect":false}),
    )?;
    host("sketch.finish", json!({}))?;
    host(
        "sketch.create",
        json!({"plane":{"origin":[0,0,z],"x_dir":[1,0,0],"y_dir":[0,0,1]},"frame":"component","name":"ZA worm axis"}),
    )?;
    host("sketch.line", json!({"points":[[0,0],[0,length]]}))?;
    host("sketch.finish", json!({}))?;
    host(
        "solid.sweep",
        json!({"sketch":"ZA transverse section","path_sketch":"ZA worm axis","path":["l1"],"twist":twist,"operation":"new","name":"ZA screw surface","body_name":"Worm ZA"}),
    )?;
    progress.complete(if pair {
        "колесо"
    } else {
        "проверка"
    });
    if is_preview && !pair {
        return preview::finish(report, &mut progress);
    }
    if let (Some(worm_id), Some(ref sections)) = (worm_occurrence, sections) {
        let outer_radius = report["wheel_outer_diameter_mm"].as_f64().ok_or_else(|| {
            PluginError::Trap("Missing ZA wheel blank outside diameter".into())
        })? / 2.0;
        let wheel_id = build_wheel(sections, wheel_root, face_width, blank_width, outer_radius)?;
        progress.complete("компоновка");
        host("component.activate", json!({"component":0}))?;
        let wheel_local = [
            [0.0, 0.0, 1.0, 0.0],
            [-1.0, 0.0, 0.0, cutter.center],
            [0.0, -1.0, 0.0, 0.0],
        ];
        if let Some(att) = &att {
            move_placed_occurrence(worm_id, att.pose(crate::attachment::IDENTITY))?;
            move_placed_occurrence(wheel_id, att.pose(wheel_local))?;
        } else {
            move_placed_occurrence(wheel_id, wheel_local)?;
        }
        if is_preview {
            progress.complete("предпросмотр");
            return preview::finish(report, &mut progress);
        }
        report["wheel_geometry_generated"] = json!(true);
        if !parts {
            let (parents, worm_world, wheel_world) = match &att {
                Some(att) => {
                    let mounts = att.mounts()?;
                    let world = |(p, a): ([f64; 3], [f64; 3])| (att.point(p), att.direction(a));
                    ([mounts[0], mounts[1]], world(worm_shaft), world(wheel_shaft))
                }
                None => ([0, 0], worm_shaft, wheel_shaft),
            };
            make_motion_link(
                ("Worm shaft", worm_id, worm_world.0, worm_world.1),
                ("Wheel shaft", wheel_id, wheel_world.0, wheel_world.1),
                [f64::from(starts), f64::from(teeth)],
                true,
                parents,
            )?;
            if att.is_some() {
                report["motion_study"] = crate::attachment::study("Worm shaft", 360.0)?;
            }
        }
        progress.complete("проверка");
    }
    {
        let names: &[&str] = if pair { &["Worm ZA", "Wheel"] } else { &["Worm ZA"] };
        let m = host("inspect.measure", json!({"bodies":names}))?;
        let bodies = m["bodies"].as_array().map_or(&[][..], Vec::as_slice);
        let valid = names.iter().all(|name| {
            let mut named = bodies
                .iter()
                .filter(|body| body["name"].as_str() == Some(*name));
            named.next().is_some_and(|body| {
                body["closed"].as_bool() == Some(true)
                    && body["kernel"]["shells"] == 1
                    && body["volume_mm3"]
                        .as_f64()
                        .is_some_and(|v| v.is_finite() && v > 0.0)
            }) && named.next().is_none()
        });
        if !valid {
            return Err(PluginError::Trap(format!(
                "ZA build did not produce the required closed solids: {m}"
            )));
        }
    }
    host("view.fit", json!({}))?;
    report["geometry_generated"] = json!(true);
    host("storage.set", json!({"document":report}))?;
    progress.complete("готово");
    Ok(report.to_string())
}
