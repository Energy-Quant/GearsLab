//! Native SolidCraft adapter for the analytical epicyclic drafts.
use crate::spur::tr;
use crate::{
    Gear, PluginError, Progress,
    attachment::{self, Attachment, IDENTITY, Shaft},
    axes::Matrix,
    cylindrical,
    epicyclic::{Cycloidal, HousingProfile, Planetary, Stage, Stator, Teeth},
    field, host, manufacture, move_placed_occurrence, outline, preview, reference,
    require_clean_joint, workflow,
};
use serde_json::{Value, json};
use std::f64::consts::TAU;

const INPUT_FLANGE_BASE: f64 = -2.5;
const INPUT_FLANGE_HEIGHT: f64 = 2.0;

pub(super) fn handles(entry: &str) -> bool {
    matches!(entry, "planetary-draft" | "cycloidal-draft")
}

pub(super) fn fields(entry: &str, params: &str) -> Result<String, PluginError> {
    fields_with_inspection(entry, params, || {
        host(
            "document.inspect",
            json!({"bodies":"names","timeline":"summary"}),
        )
    })
}

pub(super) fn fields_with_inspection(
    entry: &str,
    params: &str,
    inspect: impl FnOnce() -> Result<Value, PluginError>,
) -> Result<String, PluginError> {
    let v = reference::input(params)?;
    let patch = match Stage::solve(entry, &v) {
        Ok(stage) => {
            let (value, mut hint) = stage.summary();
            let doc = inspect()?;
            hint.push_str(if workflow::parts(&v) {
                tr(
                    " Запуск создаст детали без сопряжений.",
                    " Run will create parts without joints.",
                )
            } else if workflow::attached(&v) {
                tr(
                    " Запуск привяжет механизм к выбранной центральной базе.",
                    " Run will attach the mechanism to the selected central datum.",
                )
            } else if crate::blank_document(&doc) {
                tr(
                    " В 3D показана компоновка. Запуск создаст сборку.",
                    " The layout is shown in 3D. Run will create the assembly.",
                )
            } else {
                tr(
                    " Только предпросмотр. Чтобы создать сборку, откройте новый пустой документ.",
                    " Preview only. To create the assembly, open a new empty document.",
                )
            });
            json!({"reference_result":{"value":value,"hint":hint}})
        }
        Err(error) => json!({"reference_result":{"value":tr("Проверьте ввод", "Check the input"),"hint":error.message}}),
    };
    Ok(patch.to_string())
}

fn polar(radius: f64, angle: f64) -> [f64; 2] {
    [radius * angle.cos(), radius * angle.sin()]
}

fn member(name: &str) -> Result<u64, PluginError> {
    host(
        "component.create",
        json!({"name":name,"parent":0,"activate":true,"grounded":false}),
    )?["occurrence"]
        .as_u64()
        .ok_or_else(|| PluginError::Trap(format!("{name} has no occurrence")))
}

fn extrude_profile(
    sketch: &str,
    polygon: Option<&[[f64; 2]]>,
    circles: &[([f64; 2], f64)],
    z: f64,
    height: f64,
    body: &str,
) -> Result<(), PluginError> {
    host(
        "sketch.create",
        json!({"plane":"XY","offset":z,"name":sketch}),
    )?;
    if let Some(points) = polygon {
        host(
            "sketch.line",
            json!({"points":points,"closed":true,"connect":false}),
        )?;
    }
    for (center, radius) in circles {
        host(
            "sketch.circle.center",
            json!({"center":center,"radius":radius,"connect":false}),
        )?;
    }
    host("sketch.finish", json!({}))?;
    host(
        "solid.extrude",
        json!({"sketch":sketch,"distance":height,"operation":"new","name":format!("{body} profile"),"body_name":body}),
    )?;
    Ok(())
}

fn cylinder(
    feature: &str,
    radius: f64,
    height: f64,
    base: [f64; 3],
    operation: &str,
    target: Option<&str>,
    body: Option<&str>,
) -> Result<(), PluginError> {
    let mut params =
        json!({"radius":radius,"height":height,"base":base,"name":feature,"operation":operation});
    if let Some(target) = target {
        params["targets"] = json!([target]);
    }
    if let Some(body) = body {
        params["body_name"] = json!(body);
    }
    host("solid.cylinder", params)?;
    Ok(())
}

fn place(att: Option<&Attachment>, occurrence: u64, local: Matrix) -> Result<(), PluginError> {
    if att.is_some() || local != IDENTITY {
        move_placed_occurrence(occurrence, att.map_or(local, |frame| frame.pose(local)))?;
    }
    Ok(())
}

fn mount(att: Option<&Attachment>) -> Result<u64, PluginError> {
    match att {
        Some(frame) => frame
            .mounts()?
            .first()
            .copied()
            .ok_or_else(|| PluginError::Trap("Missing central support".into())),
        None => Ok(0),
    }
}

fn revolute(
    att: Option<&Attachment>,
    name: &str,
    a: u64,
    b: u64,
    local: [f64; 3],
) -> Result<(), PluginError> {
    let point = att.map_or(local, |frame| frame.point(local));
    let z = [0., 0., 1.];
    let axis = att.map_or(z, |frame| frame.direction(z));
    let reply = host(
        "joint.as_built",
        json!({"type":"revolute","name":name,"a":a,"b":b,
            "at":{"occurrence":b,"point":point,"z":axis},"quiet":true}),
    )?;
    require_clean_joint(&reply, &format!("{name} joint"))
}

fn rigid(name: &str, a: u64, b: u64) -> Result<(), PluginError> {
    let reply = host(
        "joint.as_built",
        json!({"type":"rigid","name":name,"a":a,"b":b,"quiet":true}),
    )?;
    require_clean_joint(&reply, &format!("{name} joint"))
}

fn motion_link(a: &str, b: &str, ratio: f64) -> Result<(), PluginError> {
    let reply = host(
        "joint.motion_link",
        json!({"a":a,"b":b,"ratio":ratio,"quiet":true}),
    )?;
    require_clean_joint(&reply, &format!("motion link {a} -> {b}"))?;
    if reply["link"].as_u64().is_none() {
        return Err(PluginError::Trap(format!(
            "motion link {a} -> {b} returned no link: {reply}"
        )));
    }
    Ok(())
}

fn verify_closed(measured: &Value, expected: &[&str], what: &str) -> Result<(), PluginError> {
    let valid = measured["bodies"].as_array().is_some_and(|bodies| {
        bodies.len() == expected.len()
            && expected.iter().all(|name| {
                bodies.iter().any(|body| {
                    body["name"].as_str() == Some(*name)
                        && body["closed"].as_bool() == Some(true)
                        && body["volume_mm3"].as_f64().is_some_and(|v| v > 0.0)
                })
            })
    });
    if valid {
        Ok(())
    } else {
        Err(PluginError::Trap(format!(
            "{what} did not produce the required closed solids: {measured}"
        )))
    }
}

fn build_planetary(
    p: &Planetary,
    geometry_only: bool,
    att: Option<&Attachment>,
    progress: &mut Progress,
) -> Result<(), PluginError> {
    let build = |role: &str,
                 gear: Gear,
                 points: &[[f64; 2]],
                 circle: Option<f64>,
                 progress: &mut Progress| {
        if p.teeth == Teeth::Spur {
            let circles: Vec<_> = circle.into_iter().map(|r| ([0.0, 0.0], r)).collect();
            let sketch = if role == "Ring" {
                "Ring cavity".into()
            } else {
                format!("{role} outline")
            };
            extrude_profile(&sketch, Some(points), &circles, 0.0, p.w, role)
        } else {
            cylindrical::twisted_outline(
                role,
                points,
                circle,
                p.sections(gear, role == "Sun"),
                None,
                |label| progress.complete(&format!("{role}: {label}")),
            )
        }
    };
    let sun = member("Sun")?;
    build(
        "Sun",
        p.sun,
        &outline(p.sun, p.alpha, 0.0, 0.0),
        None,
        progress,
    )?;
    let ring = member("Ring")?;
    build(
        "Ring",
        p.ring,
        &p.ring_outline,
        Some(p.ring_outer),
        progress,
    )?;

    progress.complete(tr("сателлиты", "planets"));
    let mut planets = Vec::new();
    for i in 0..p.n {
        let name = format!("Planet {}", i + 1);
        let occurrence = member(&name)?;
        if i == 0 || p.teeth == Teeth::Spur {
            build(
                &name,
                p.planet,
                &outline(p.planet, p.alpha, 0.0, 0.0),
                Some(0.35 * p.planet.pitch),
                progress,
            )?;
        } else {
            // All planet definitions still coincide locally; place them only after copying.
            let copied = host(
                "solid.move",
                json!({"bodies":["Planet 1"],"copy":true,"translate":[0,0,0],
                    "body_name":name,"name":format!("{name} teeth copy")}),
            )?;
            if copied["created_bodies"] != json!([name]) {
                return Err(PluginError::Trap(format!(
                    "No single planet copy: {copied}"
                )));
            }
        }
        planets.push((i, occurrence, name));
    }

    progress.complete(tr("водило", "carrier"));
    let carrier = member("Carrier")?;
    cylinder(
        "Carrier plate",
        p.a + 0.5 * p.planet.pitch,
        0.5 * p.w,
        [0.0, 0.0, p.w + 0.5],
        "new",
        None,
        Some("Carrier"),
    )?;

    let mut centers = Vec::new();
    for (i, occurrence, _) in &planets {
        let (x, y, _) = p.station(*i);
        centers.push((x, y, occurrence));
        cylinder(
            "Carrier pin",
            0.32 * p.planet.pitch,
            p.w + 0.5 + 0.25 * p.w,
            [x, y, 0.0],
            "join",
            Some("Carrier"),
            None,
        )?;
    }

    host("component.activate", json!({"component":0}))?;
    for id in [sun, ring, carrier] {
        place(att, id, IDENTITY)?;
    }
    for (i, occurrence, _) in &planets {
        let (x, y, phase) = p.station(*i);
        let (s, c) = phase.sin_cos();
        place(
            att,
            *occurrence,
            [[c, -s, 0.0, x], [s, c, 0.0, y], [0.0, 0.0, 1.0, 0.0]],
        )?;
    }

    progress.complete(if geometry_only {
        tr("компоновка", "layout")
    } else {
        tr("связи", "joints")
    });
    if geometry_only {
        return Ok(());
    }
    let support = mount(att)?;
    rigid("Ring fixed", support, ring)?;
    revolute(att, "Sun shaft", support, sun, [0.0, 0.0, 0.0])?;
    revolute(att, "Carrier shaft", support, carrier, [0.0, 0.0, 0.0])?;
    for (i, (_, occurrence, _)) in planets.iter().enumerate() {
        let (x, y, _) = centers[i];
        revolute(
            att,
            &format!("Planet {} shaft", i + 1),
            carrier,
            *occurrence,
            [x, y, 0.0],
        )?;
    }
    motion_link("Sun shaft", "Carrier shaft", p.out)?;
    for i in 0..p.n {
        motion_link("Sun shaft", &format!("Planet {} shaft", i + 1), p.rel)?;
    }
    Ok(())
}

fn stator_pin_name(i: u32) -> String {
    format!("Stator pin {}", i + 1)
}

fn pins(
    target: &str,
    n: u32,
    pitch: f64,
    radius: f64,
    z: f64,
    height: f64,
) -> Result<(), PluginError> {
    let name = format!("{target} pin circle");
    host(
        "sketch.create",
        json!({"plane":"XY","offset":z,"name":name}),
    )?;
    for i in 0..n {
        let center = polar(pitch, TAU * f64::from(i) / f64::from(n));
        host(
            "sketch.circle.center",
            json!({"center":center,"radius":radius,"connect":false}),
        )?;
    }
    host("sketch.finish", json!({}))?;
    host(
        "solid.extrude",
        json!({"sketch":name,"distance":height,"operation":"join","targets":[target],"name":format!("{target} pins")}),
    )?;
    Ok(())
}

fn housing(c: &Cycloidal, outer: f64, p: HousingProfile) -> Result<(), PluginError> {
    let sketch = "Stator tangent profile";
    host(
        "sketch.create",
        json!({"plane":"XY","offset":-1.,"name":sketch}),
    )?;
    host(
        "sketch.circle.center",
        json!({"center":[0.,0.],"radius":outer,"connect":false}),
    )?;
    let step = TAU / f64::from(c.n);
    let rot = |[x, y]: [f64; 2], i: u32| {
        let (s, k) = (step * f64::from(i % c.n)).sin_cos();
        [k * x - s * y, s * x + k * y]
    };
    let flip = |[x, y]: [f64; 2]| [x, -y];
    for i in 0..c.n {
        let j = i + 1;
        let arcs = [
            [
                rot(flip(p.contact), i),
                rot([c.r - c.rr, 0.], i),
                rot(p.contact, i),
            ],
            [rot(p.contact, i), rot(p.blend_mid, i), rot(p.root, i)],
            [
                rot(p.root, i),
                polar(p.pocket_radius, step * (f64::from(i) + 0.5)),
                rot(flip(p.root), j),
            ],
            [
                rot(flip(p.root), j),
                rot(flip(p.blend_mid), j),
                rot(flip(p.contact), j),
            ],
        ];
        for [start, through, end] in arcs {
            host(
                "sketch.arc.three_point",
                json!({"start":start,"through":through,"end":end,"connect":false}),
            )?;
        }
    }
    host("sketch.finish", json!({}))?;
    host(
        "solid.extrude",
        json!({"sketch":sketch,"distance":c.w+1.,"operation":"new","name":"Stator profile","body_name":"Stator"}),
    )?;
    Ok(())
}

fn build_cycloidal(
    c: &Cycloidal,
    geometry_only: bool,
    att: Option<&Attachment>,
    progress: &mut Progress,
) -> Result<(), PluginError> {
    let stator = member("Stator")?;
    match c.stator {
        Stator::Pins => {
            for i in 0..c.n {
                let [x, y] = polar(c.r, TAU * f64::from(i) / f64::from(c.n));
                let name = stator_pin_name(i);
                cylinder(
                    &name,
                    c.rr,
                    c.w + 1.0,
                    [x, y, -1.0],
                    "new",
                    None,
                    Some(&name),
                )?;
            }
        }
        Stator::Housing { outer, profile, .. } => housing(c, outer, profile)?,
    }

    progress.complete(tr("эксцентрик", "eccentric"));
    let eccentric = member("Eccentric")?;
    cylinder(
        "Input flange",
        c.bore + c.e + 1.0,
        INPUT_FLANGE_HEIGHT,
        [0.0, 0.0, INPUT_FLANGE_BASE],
        "new",
        None,
        Some("Eccentric"),
    )?;
    cylinder(
        "Eccentric journal",
        c.bore - c.relief,
        c.w + 1.0,
        [c.e, 0.0, -1.0],
        "join",
        Some("Eccentric"),
        None,
    )?;

    progress.complete(tr("диск", "disc"));
    let disk = member("Cycloid disk")?;
    let mut circles = vec![([0.0, 0.0], c.bore)];
    for i in 0..c.output_count {
        circles.push((
            polar(
                c.output_circle,
                TAU * f64::from(i) / f64::from(c.output_count),
            ),
            c.hole,
        ));
    }
    extrude_profile(
        "Cycloid disk outline",
        Some(&c.outline),
        &circles,
        0.0,
        c.w,
        "Cycloid disk",
    )?;

    progress.complete(tr("выход", "output"));
    let output = member("Output")?;
    cylinder(
        "Output plate",
        c.output_circle + c.pin + 1.0,
        0.5 * c.w,
        [0.0, 0.0, c.w + 0.5],
        "new",
        None,
        Some("Output"),
    )?;
    pins(
        "Output",
        c.output_count,
        c.output_circle,
        c.pin,
        0.,
        1.25 * c.w + 0.5,
    )?;

    host("component.activate", json!({"component":0}))?;
    for id in [stator, eccentric, output] {
        place(att, id, IDENTITY)?;
    }
    place(
        att,
        disk,
        [
            [1.0, 0.0, 0.0, c.e],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ],
    )?;
    progress.complete(if geometry_only {
        tr("компоновка", "layout")
    } else {
        tr("проверка", "check")
    });
    if geometry_only {
        return Ok(());
    }
    let support = mount(att)?;
    rigid("Stator fixed", support, stator)?;
    revolute(att, "Eccentric shaft", support, eccentric, [0.0, 0.0, 0.0])?;
    revolute(att, "Output shaft", support, output, [0.0, 0.0, 0.0])?;
    revolute(att, "Disk spin", eccentric, disk, [c.e, 0.0, 0.0])?;
    motion_link("Eccentric shaft", "Disk spin", c.rel)?;
    motion_link("Eccentric shaft", "Output shaft", c.out)?;
    Ok(())
}

pub(super) fn run(entry: &str, params: &str) -> Result<String, PluginError> {
    let v = reference::input(params)?;
    let preview = preview::active()?;
    let stage = Stage::solve(entry, &v).map_err(field)?;
    let (expected, driver): (Vec<String>, &str) = match &stage {
        Stage::Planetary(p) => {
            let mut names = vec!["Sun".to_owned(), "Ring".to_owned(), "Carrier".to_owned()];
            names.extend((1..=p.n).map(|i| format!("Planet {i}")));
            (names, "Sun shaft")
        }
        Stage::Cycloidal(c) => {
            let mut names: Vec<String> = if c.stator == Stator::Pins {
                (0..c.n).map(stator_pin_name).collect()
            } else {
                vec!["Stator".into()]
            };
            names.extend(["Eccentric", "Cycloid disk", "Output"].map(str::to_owned));
            (names, "Eccentric shaft")
        }
    };
    let expected: Vec<_> = expected.iter().map(String::as_str).collect();
    let mut reserved = expected.clone();
    if matches!(&stage, Stage::Cycloidal(c) if c.stator == Stator::Pins) {
        reserved.push("Stator");
    }
    workflow::guard(&v, &reserved, preview)?;
    let (drive, seat) = match &stage {
        Stage::Planetary(p) => ("Sun", [0.0, p.w]),
        // The input flange has a flat bottom and an exposed top band outside
        // the eccentric journal. The journal's own end is on the offset axis.
        Stage::Cycloidal(_) => (
            "Eccentric",
            [INPUT_FLANGE_BASE, INPUT_FLANGE_BASE + INPUT_FLANGE_HEIGHT],
        ),
    };
    let att = if workflow::attached(&v) {
        Some(attachment::prepare_seated(
            &v,
            &[Shaft {
                point: [0.; 3],
                axis: [0., 0., 1.],
            }],
            &[Some(seat)],
        )?)
    } else {
        None
    };
    let target = if let Some(att) = &att {
        manufacture::target(&v, att, &[Some(drive)])?
    } else {
        None
    };
    let mut report = stage.report();
    if let Some(mode) = v.get("build_mode") {
        report["build_mode"] = mode.clone();
    }
    report["preview"] = json!(preview);
    report["geometry_generated"] = json!(false);
    if preview && let Some(t) = target.as_ref() {
        return Ok(manufacture::preview_report(t, report));
    }
    let extra = match &stage {
        Stage::Planetary(p) if p.teeth != Teeth::Spur => {
            3 * cylindrical::stage_count(p.teeth == Teeth::Herringbone, false)
        }
        _ => 0,
    };
    let mut progress = Progress::new(
        5 + extra,
        match &stage {
            Stage::Planetary(_) => tr("солнце и кольцо", "sun and ring"),
            Stage::Cycloidal(_) => tr("статор", "stator"),
        },
    );
    let geometry_only = preview || workflow::parts(&v) || target.is_some();
    match &stage {
        Stage::Planetary(p) => build_planetary(p, geometry_only, att.as_ref(), &mut progress)?,
        Stage::Cycloidal(c) => build_cycloidal(c, geometry_only, att.as_ref(), &mut progress)?,
    }
    if matches!(stage, Stage::Planetary(_)) {
        progress.complete(tr("проверка", "check"));
    }
    if let Some(target) = target {
        return manufacture::finish(&target, report, &mut progress, preview);
    }
    if preview {
        return preview::finish(report, &mut progress);
    }
    let measured = host("inspect.measure", json!({"bodies":expected}))?;
    verify_closed(&measured, &expected, entry)?;
    if att.is_some() && !geometry_only {
        report["motion_study"] = attachment::study(driver, 360.)?;
    }
    report["geometry_generated"] = json!(true);
    let mut stored = report.clone();
    if let Some(object) = stored.as_object_mut() {
        object.remove("preview");
    }
    host("storage.set", json!({"document":stored}))?;
    host("view.fit", json!({}))?;
    progress.complete(tr("готово", "done"));
    Ok(report.to_string())
}
