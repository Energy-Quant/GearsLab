//! Native CAD construction for the numerical Hindley-type globoid draft.
use crate::spur::{tr, trf};
use crate::{
    PluginError, Progress, field, globoid, host, invalid, make_motion_link, move_placed_occurrence,
    manufacture, preview, reference, za_cad,
};
use serde_json::{Value, json};

pub(super) struct Prepared {
    spec: globoid::Globoid,
    worm_sections: Vec<globoid::WormSection>,
    wheel_sections: Option<Vec<crate::za::WheelSection>>,
    wheel_root: f64,
    face_width: f64,
    blank_width: f64,
}

fn new_member(name: &str) -> Result<u64, PluginError> {
    host(
        "component.create",
        json!({"name":name,"parent":0,"activate":true,"grounded":false}),
    )?["occurrence"]
        .as_u64()
        .ok_or_else(|| PluginError::Trap(format!("{name} has no occurrence")))
}

/// Pure preparation shared by form validation and execution. No host writes happen here.
pub(super) fn prepare(v: &Value, report: &mut Value, pair: bool) -> Result<Prepared, PluginError> {
    let length = reference::number(v, "worm_length_mm", 25.0).map_err(field)?;
    if !(5.0..=1000.0).contains(&length) {
        return Err(field(invalid(
            "worm_length_mm",
            tr(
                "Допустимая длина нарезки для 3D: 5–1000 мм; для глобоидного червяка дополнительно действуют пределы горловины.",
                "Allowed cutting length for 3D: 5–1000 mm; the globoid worm additionally has throat limits.",
            ),
        )));
    }
    let pressure = reference::number(v, "axial_pressure_angle_deg", 20.0).map_err(field)?;
    if !(14.5..=25.0).contains(&pressure) {
        return Err(field(invalid(
            "axial_pressure_angle_deg",
            tr(
                "Допустимый номинальный угол: 14,5–25°.",
                "Allowed nominal angle: 14.5–25°.",
            ),
        )));
    }
    let starts = report["input"]["starts"].as_u64().unwrap() as u32;
    if !(1..=4).contains(&starts) {
        return Err(field(invalid(
            "starts",
            tr(
                "3D-построение ограничено четырьмя заходами червяка; это не ограничение справочного расчёта.",
                "The 3D build is limited to four worm starts; this is not a limit of the reference calculation.",
            ),
        )));
    }
    let teeth = report["input"]["wheel_teeth"].as_u64().unwrap() as u32;
    let diameters = |key: &str, i: usize| report[key][i].as_f64().unwrap() / 2.0;
    let pitch_radius = diameters("reference_diameters_mm", 0);
    let root = diameters("root_diameters_mm", 0);
    let wheel_root = diameters("root_diameters_mm", 1);
    let tip = report["worm_tip_diameter_mm"].as_f64().unwrap() / 2.0;
    let center = report["center_mm"].as_f64().unwrap();
    let spec = globoid::Globoid {
        starts,
        teeth,
        axial_pitch: report["axial_pitch_mm"].as_f64().unwrap(),
        center,
        pitch_radius,
        root_radius: root,
        tip_radius: tip,
        pressure_angle: pressure.to_radians(),
        length,
    };
    let worm_sections = spec.worm_sections().map_err(field)?;
    let width = if pair {
        let width = reference::number(v, "wheel_face_width_mm", 8.0).map_err(field)?;
        if !(1.0..=1000.0).contains(&width) {
            return Err(field(invalid(
                "wheel_face_width_mm",
                tr(
                    "Допустимая ширина зубчатого венца: 1–1000 мм; фактический предел задаёт численная огибающая.",
                    "Allowed toothed-rim width: 1–1000 mm; the actual limit is set by the numeric envelope.",
                ),
            )));
        }
        Some(width)
    } else {
        None
    };
    let mut wheel_sections = None;
    let mut blank_width = 0.0;
    if let Some(width) = width {
        let blank = reference::number(v, "wheel_blank_width_mm", 0.0).map_err(field)?;
        if !(blank == 0.0 || (width..=1000.0).contains(&blank)) {
            return Err(field(invalid(
                "wheel_blank_width_mm",
                trf!(
                    "Ширина заготовки: 0 (как у зубчатого венца) либо от ширины венца {width} мм до 1000 мм.",
                    "Blank width: 0 (same as the toothed rim) or from the rim width {width} mm to 1000 mm."
                ),
            )));
        }
        blank_width = if blank == 0.0 { width } else { blank };
        let m = report["input"]["axial_module_mm"].as_f64().unwrap();
        // Keep the same user-visible blank clamp design choice as the cylindrical draft,
        // expressly without presenting its ZA/GOST formula as a globoid standard.
        let throat_diameter = report["wheel_throat_diameter_mm"].as_f64().unwrap();
        let outer_diameter = throat_diameter + 6.0 * m / (f64::from(starts) + 2.0);
        let sections = spec
            .wheel_sections(width, wheel_root, outer_diameter / 2.0)
            .map_err(field)?;
        report["input"]["wheel_face_width_mm"] = json!(width);
        report["input"]["wheel_blank_width_mm"] = json!(blank);
        report["wheel_blank_width_mm"] = json!(blank_width);
        report["wheel_outer_diameter_mm"] = json!(outer_diameter);
        report["wheel_outer_diameter_basis"] =
            json!("selected_blank_trim_design_choice_not_din_iso_globoid_standard");
        report["wheel_blank_shoulder_diameter_mm"] = json!(2.0 * wheel_root);
        report["wheel_sections"] = json!(sections
            .iter()
            .map(|s| {
                json!({"axial_mm":s.axial,"tip_radius_mm":s.tip_radius,"active_root_radius_mm":s.active_root_radius,"max_contact_axial_mm":s.max_contact_axial})
            })
            .collect::<Vec<_>>());
        wheel_sections = Some(sections);
    }
    report["type"] = json!(if pair {
        "globoid_worm_pair"
    } else {
        "globoid_worm_draft"
    });
    report["input"]["worm_form"] = json!("globoid");
    report["input"]["worm_length_mm"] = json!(length);
    report["profile_method"] = json!("hindley_straight_generating_line_numeric_sections_v1");
    report["geometry_meaning"] = json!(
        "form-class numerical draft; no DIN/ISO cylindrical-worm conformity, TCA, efficiency or rating"
    );
    report["tooth_contact_validated"] = json!(false);
    report["rated"] = json!(false);
    report["numeric_discretization"] = json!({
        "worm axial stations": worm_sections.len(),
        "worm radial flank samples per side": 9,
        "wheel radial samples per flank": 9,
        "wheel sweep psi samples per radius": 41,
        "maximum worm station rotation_deg": 15.0,
        "root relief_mm": 0.08 * report["input"]["axial_module_mm"].as_f64().unwrap(),
    });
    report["throat_reference"] = json!({
        "straight_generating_line":"wheel_meridian_hindley_type_draft",
        "axial_thread_pitch_mm": report["axial_pitch_mm"].as_f64().unwrap(),
        "lead_angle_at_throat_deg": report["lead_angle_deg"].as_f64().unwrap(),
        "measurement_location":"throat_only",
    });
    let end = worm_sections.last().unwrap();
    let throat = &worm_sections[worm_sections.len() / 2];
    report["worm_section_diameters_mm"] = json!({
        "throat_root": 2.0 * throat.root_radius,
        "throat_tip": 2.0 * throat.tip_radius,
        "end_root": 2.0 * end.root_radius,
        "end_tip": 2.0 * end.tip_radius,
        "end_axial_mm": end.z,
    });
    report["wheel_geometry_generated"] = json!(false);
    report["preview"] = json!(false);
    Ok(Prepared {
        spec,
        worm_sections,
        wheel_sections,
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
            tr(
                "Отдельный червяк не является передачей: установка на валы доступна только для пары.",
                "A lone worm is not a transmission: shaft mounting is available only for the pair.",
            ),
        )));
    }
    let parts = crate::workflow::parts(v);
    let prepared = prepare(v, &mut report, pair)?;
    let is_preview = preview::active()?;
    crate::workflow::guard(v, &["Globoid worm", "Worm", "Wheel"], is_preview)?;
    let Prepared {
        spec,
        worm_sections,
        wheel_sections,
        wheel_root,
        face_width,
        blank_width,
    } = prepared;
    let center = spec.center;
    let starts = spec.starts;
    let teeth = spec.teeth;
    let worm_shaft = ([0.0; 3], [0.0, 0.0, 1.0]);
    let wheel_shaft = ([0.0, center, 0.0], [1.0, 0.0, 0.0]);
    let att = if attached {
        Some(crate::attachment::prepare_seated(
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
            &[
                worm_sections
                    .first()
                    .zip(worm_sections.last())
                    .map(|(low, high)| [low.z, high.z]),
                wheel_sections
                    .as_deref()
                    .and_then(|sections| za_cad::wheel_seats(sections, face_width, blank_width)),
            ],
        )?)
    } else {
        None
    };
    let target = if let Some(att) = &att {
        manufacture::target(v, att, &[Some("Globoid worm"), Some("Wheel")])?
    } else {
        None
    };
    if let Some(mode) = v.get("build_mode") {
        report["input"]["build_mode"] = mode.clone();
        report["build_mode"] = mode.clone();
    }
    if is_preview && let Some(t) = target.as_ref() {
        return Ok(manufacture::preview_report(t, report));
    }
    let mut progress = Progress::new(if pair { 4 } else { 2 }, tr("глобоидный червяк", "globoid worm"));
    let worm_occurrence = pair.then(|| new_member("Worm")).transpose()?;
    let mut loft_sections = Vec::new();
    for (i, section) in worm_sections.iter().enumerate() {
        let name = format!("Globoid worm section {:03}", i + 1);
        preview::section(&name, section.z, &section.outline, &[])?;
        loft_sections.push(json!({"sketch":name}));
    }
    // A single smooth loft over the complete hourglass can reindex densely
    // sampled vertices across more than eight turns of total flank twist.  Build
    // short indexed spans instead; adjoining spans share only their planar cap,
    // so the boolean explicitly accepts touching solids rather than hiding a gap.
    let sections_per_loft = 3usize;
    let advance = sections_per_loft - 1;
    for part in 0..(loft_sections.len() - 1).div_ceil(advance) {
        let first_index = part * advance;
        let last_index = (first_index + sections_per_loft).min(loft_sections.len());
        let chunk = &loft_sections[first_index..last_index];
        let first = part == 0;
        let mut command = json!({
            "sections":chunk,
            "operation":if first { "new" } else { "join" },
            "name":format!("globoid worm indexed sectional loft {:02}",part+1),
        });
        if first {
            command["body_name"] = json!("Globoid worm");
        } else {
            command["touching"] = json!("one_body");
            command["targets"] = json!(["Globoid worm"]);
        }
        host("solid.loft", command)?;
    }
    progress.complete(if pair {
        tr("колесо", "wheel")
    } else {
        tr("проверка", "check")
    });
    if is_preview && !pair {
        return preview::finish(report, &mut progress);
    }
    if let (Some(worm_id), Some(ref sections)) = (worm_occurrence, wheel_sections) {
        let outer_radius = report["wheel_outer_diameter_mm"].as_f64().ok_or_else(|| {
            PluginError::Trap("Missing globoid wheel blank outside diameter".into())
        })? / 2.0;
        let wheel_id =
            za_cad::build_wheel(sections, wheel_root, face_width, blank_width, outer_radius)?;
        progress.complete(tr("компоновка", "layout"));
        host("component.activate", json!({"component":0}))?;
        let wheel_local = [
            [0.0, 0.0, 1.0, 0.0],
            [-1.0, 0.0, 0.0, center],
            [0.0, -1.0, 0.0, 0.0],
        ];
        if let Some(att) = &att {
            move_placed_occurrence(worm_id, att.pose(crate::attachment::IDENTITY))?;
            move_placed_occurrence(wheel_id, att.pose(wheel_local))?;
        } else {
            move_placed_occurrence(wheel_id, wheel_local)?;
        }
        if let Some(target) = target {
            report["wheel_geometry_generated"] = json!(!is_preview);
            return manufacture::finish(&target, report, &mut progress, is_preview);
        }
        if is_preview {
            progress.complete(tr("предпросмотр", "preview"));
            return preview::finish(report, &mut progress);
        }
        report["wheel_geometry_generated"] = json!(true);
        if !parts {
            let (parents, worm_world, wheel_world) = match &att {
                Some(att) => {
                    let mounts = att.mounts()?;
                    let world = |(p, a): ([f64; 3], [f64; 3])| (att.point(p), att.direction(a));
                    (
                        [mounts[0], mounts[1]],
                        world(worm_shaft),
                        world(wheel_shaft),
                    )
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
        progress.complete(tr("проверка", "check"));
    }
    {
        let names: Vec<&str> = if pair {
            vec!["Globoid worm", "Wheel"]
        } else {
            vec!["Globoid worm"]
        };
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
                "globoid build did not produce the required closed solids: {m}"
            )));
        }
    }
    host("view.fit", json!({}))?;
    report["geometry_generated"] = json!(true);
    host("storage.set", json!({"document":report}))?;
    progress.complete(tr("готово", "done"));
    Ok(report.to_string())
}
