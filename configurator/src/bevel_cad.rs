use crate::spur::tr;
use crate::bevel::stock::{self, Stock};
use crate::{
    PluginError, Progress, bevel, closed_pair_valid, field, host, invalid, model_kinematics,
    attachment, manufacture, move_placed_occurrence, preview, reference, workflow,
};
use serde_json::{Value, json};

fn member(
    name: &str,
    rim: &bevel::Rim,
    blank: &bevel::FaceBlank,
    backing: &Stock,
    teeth: u32,
) -> Result<u64, PluginError> {
    let comp = host(
        "component.create",
        json!({"name":name,"parent":0,"activate":true,"grounded":false}),
    )?;
    let id = comp["occurrence"]
        .as_u64()
        .ok_or_else(|| PluginError::Trap(format!("{name} has no occurrence")))?;
    let mut sections = Vec::new();
    let bounds = blank.meridian();
    debug_assert!((rim.inner_scale - blank.k).abs() < 1e-12);
    let margin = 0.1_f64.min(0.1 * bounds[2][1]);
    for (end, z) in [
        ("toe", bounds[2][1] - margin),
        ("heel", bounds[4][1] + margin),
    ] {
        let sketch = format!("{name} {end}");
        host(
            "sketch.create",
            json!({"plane":"XY","offset":z,"name":sketch}),
        )?;
        let points = rim.section_at(teeth, z);
        host(
            "sketch.line",
            json!({"points":points,"closed":true,"connect":false}),
        )?;
        host("sketch.finish", json!({}))?;
        sections.push(json!({"sketch":sketch}));
    }
    host(
        "solid.loft",
        json!({"sections":sections,"operation":"new","name":format!("{name} tooth sector"),"body_name":name}),
    )?;
    let sk = format!("{name} blank meridian");
    host(
        "sketch.create",
        json!({"plane":{"origin":[0,0,0],"x_dir":[1,0,0],"y_dir":[0,0,1]},"frame":"component","name":sk}),
    )?;
    host(
        "sketch.line",
        json!({"points":bounds,"closed":true,"connect":false}),
    )?;
    host("sketch.finish", json!({}))?;
    host(
        "solid.revolve",
        json!({"sketch":sk,"axis":"y","angle":360,"operation":"intersect","targets":[name],"name":format!("{name} conical face limits")}),
    )?;
    host(
        "solid.pattern.circular",
        json!({"bodies":[name],"join":true,"axis":"Z","count":teeth,"name":format!("{name} teeth")}),
    )?;
    let sketch = backing.add(name)?;
    stock::hide_sketch(&comp, sketch)?;
    Ok(id)
}

pub(super) fn run(v: &Value, mut report: Value, octoid: bool) -> Result<String, PluginError> {
    let is_preview = preview::active()?;
    workflow::guard(v, &["Pinion", "Wheel"], is_preview)?;
    let spec = reference::bevel_input(v).map_err(field)?;
    let r = bevel::solve(spec).map_err(field)?;
    let backlash = reference::number(v, "backlash_mm", 0.15).map_err(field)?;
    if !(0.0..=1.0).contains(&backlash) {
        return Err(field(invalid(
            "backlash_mm",
            tr("Допустимый боковой зазор: 0–1 мм.", "Allowed backlash: 0–1 mm."),
        )));
    }
    let rim = |i: usize| {
        bevel::rim(
            spec.teeth[i],
            r.pitch_angle_deg[i].to_radians(),
            spec.pressure_angle_deg.to_radians(),
            r.outer_distance,
            spec.face_width,
            spec.outer_module,
            backlash,
        )
        .map_err(field)
    };
    let addenda = if octoid {
        let coeff = |key| {
            let h = reference::number(v, key, 1.0)?;
            if !(0.35..=1.65).contains(&h) {
                return Err(invalid(
                    key,
                    tr(
                        "Допустимый коэффициент головки: 0,35–1,65.",
                        "Allowed addendum coefficient: 0.35–1.65.",
                    ),
                ));
            }
            Ok(h)
        };
        let addenda = [
            coeff("pinion_addendum_coefficient").map_err(field)?,
            coeff("wheel_addendum_coefficient").map_err(field)?,
        ];
        let mean_module = spec.outer_module * (1.0 - 0.5 * spec.face_width / r.outer_distance);
        report["input"]["addendum_coefficients"] = json!(addenda);
        report["mean_addenda_mm"] = json!(addenda.map(|h| h * mean_module));
        report["root_transition"] = json!("tangent_blend_not_tool_envelope");
        addenda
    } else {
        [1.; 2]
    };
    report["type"] = json!(if octoid {
        "straight_bevel_octoid_draft"
    } else {
        "straight_bevel_draft"
    });
    report["profile_method"] = json!(if octoid {
        "bruyere_flat_crown_rack_octoid_v1"
    } else {
        "spherical_involute_ruled_draft_v1"
    });
    report["backlash_mm"] = json!(backlash);
    report["tooth_contact_validated"] = json!(false);
    report["preview"] = json!(is_preview);
    let blanks = [0, 1].map(|i| {
        bevel::FaceBlank::new(
            r.outer_distance,
            r.pitch_angle_deg[i].to_radians(),
            spec.face_width,
            spec.outer_module,
            addenda[i] * spec.outer_module,
            if octoid {
                (addenda[1 - i] + 0.2) * spec.outer_module
            } else {
                1.25 * spec.outer_module
            },
        )
    });
    let tip_ends = blanks.each_ref().map(|b| b.end(1., b.ha));
    report["blank_method"] = json!("normal_back_cones_flat_web_v1");
    report["outer_tip_diameters_mm"] = json!(tip_ends.map(|p| 2. * p[0]));
    report["outer_tip_axial_mm"] = json!(tip_ends.map(|p| p[1]));
    let [pinion, wheel] = if octoid {
        bevel::octoid_rims(spec, &r, addenda, backlash).map_err(field)?
    } else {
        [rim(0)?, rim(1)?]
    };
    let requirement = stock::sizing(spec.teeth, r.mean_diameter, Some(0.)).map_err(field)?;
    let trims = blanks.each_ref().map(bevel::FaceBlank::meridian);
    let plan = |i| Stock::new(i, &trims[i], r.pitch_angle_deg[i].to_radians(), requirement);
    let stock = [plan(0).map_err(field)?, plan(1).map_err(field)?];
    stock::check_pair(
        &stock,
        [&trims[0], &trims[1]],
        [Some(pinion.enclosing_cone_slope()), Some(wheel.enclosing_cone_slope())],
        spec.shaft_angle_deg.to_radians(),
        0.,
    ).map_err(field)?;
    report["root_backing"] = stock::report(requirement, &stock);
    let wheel_pose = bevel::wheel_pose(spec.shaft_angle_deg, spec.teeth[1]);
    let origin = [0.; 3];
    let pinion_axis = [0., 0., 1.];
    let wheel_axis = wheel_pose.map(|row| row[2]);
    let att = if workflow::attached(v) {
        let seats = stock.each_ref().map(|backing| Some(backing.seats));
        Some(attachment::prepare_seated(
            v,
            &[
                attachment::Shaft {
                    point: origin,
                    axis: pinion_axis,
                },
                attachment::Shaft {
                    point: origin,
                    axis: wheel_axis,
                },
            ],
            &seats,
        )?)
    } else {
        None
    };
    let target = if let Some(att) = &att {
        manufacture::target(v, att, &[Some("Pinion"), Some("Wheel")])?
    } else {
        None
    };
    if workflow::parts(v) || att.is_some() {
        report["build_mode"] = v["build_mode"].clone();
    }
    if is_preview && let Some(t) = target.as_ref() {
        return Ok(manufacture::preview_report(t, report));
    }
    let mut progress = Progress::new(4, tr("шестерня", "pinion"));
    let a = member("Pinion", &pinion, &blanks[0], &stock[0], spec.teeth[0])?;
    progress.complete(tr("колесо", "wheel"));
    let b = member("Wheel", &wheel, &blanks[1], &stock[1], spec.teeth[1])?;
    progress.complete(tr("компоновка", "layout"));
    host("component.activate", json!({"component":0}))?;
    if let Some(frame) = &att {
        move_placed_occurrence(a, frame.pose(attachment::IDENTITY))?;
    }
    move_placed_occurrence(b, att.as_ref().map_or(wheel_pose, |f| f.pose(wheel_pose)))?;
    progress.complete(if is_preview || workflow::parts(v) || target.is_some() {
        tr("проверка", "check")
    } else {
        tr("связи", "joints")
    });
    if let Some(target) = target {
        return manufacture::finish(&target, report, &mut progress, is_preview);
    }
    if is_preview {
        return preview::finish(report, &mut progress);
    }
    if !workflow::parts(v) {
        let center = att.as_ref().map_or(origin, |f| f.point(origin));
        let direction = |d| att.as_ref().map_or(d, |f| f.direction(d));
        model_kinematics(
            (a, center, direction(pinion_axis)),
            (b, center, direction(wheel_axis)),
            r.outer_diameter.map(|d| d / 2.0),
            workflow::parents(att.as_ref())?,
        )?;
    }
    let measured = host("inspect.measure", json!({"bodies":["Pinion","Wheel"]}))?;
    if !closed_pair_valid(&measured) {
        return Err(PluginError::Trap(format!(
            "bevel draft did not produce two closed bodies: {measured}"
        )));
    }
    if att.is_some() {
        report["motion_study"] = attachment::study("Pinion shaft", 360.)?;
    }
    host("view.fit", json!({}))?;
    report["geometry_generated"] = json!(true);
    host("storage.set", json!({"document":report}))?;
    progress.complete(tr("готово", "done"));
    Ok(report.to_string())
}
