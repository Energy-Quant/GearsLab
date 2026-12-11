//! Native integral-shaft machining geometry in the plugin's build transaction.
use crate::{
    PluginError, Progress, attachment::Attachment, design_token, field, host, invalid, spur::tr,
    workflow,
};
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, PluginError>;

const CONTACT_MM: f64 = 1e-6;
const MIN_OVERLAP_MM3: f64 = 1e-6;

pub(super) struct Target {
    stock: String,
    role: String,
    placement: Placement,
    stock_geometry: Solid,
}

#[derive(PartialEq)]
struct Placement {
    component: u64,
    occurrence: Option<u64>,
    state: Value,
}

pub(super) fn enabled(v: &Value) -> bool {
    v["join_selected"] == true
}

fn require_attached(v: &Value) -> Result<()> {
    if enabled(v) && !workflow::attached(v) {
        return Err(field(invalid(
            "join_selected",
            tr(
                "Объединение с заготовкой доступно в режиме «Установить на валы».",
                "Joining a shaft blank requires Attach to model mode.",
            ),
        )));
    }
    Ok(())
}

pub(super) fn preview_report(target: &Target, mut data: Value) -> String {
    // The preview flag also comes from plugin.run in command sessions, where edits
    // can be adopted by the live document. Make manufacturing preview read-only.
    data["preview"] = json!(true);
    data["preview_geometry"] = json!(false);
    data["geometry_generated"] = json!(false);
    data["target_body"] = json!(target.stock);
    data["role_body"] = json!(target.role);
    data["join_verified"] = json!(false);
    data["manufacturing_status"] = json!(tr(
        "Базы и заготовка проверены. Контакт и объединение проверяются при применении.",
        "References and blank checked. Apply checks contact and performs the join.",
    ));
    data.to_string()
}

pub(super) fn unsupported() -> PluginError {
    field(invalid(
        "join_selected",
        tr(
            "Эта команда не объединяет деталь с заготовкой. Откройте построение передачи в режиме установки на валы.",
            "This command does not join a shaft blank. Open a transmission builder in Attach to model mode.",
        ),
    ))
}

fn bad(ru: &'static str, en: &'static str) -> PluginError {
    field(invalid("join_target", tr(ru, en)))
}

fn invalid_stock() -> PluginError {
    bad(
        "Выберите грань одной замкнутой заготовки в корне или в единственном редактируемом экземпляре первого уровня.",
        "Pick a face of one closed shaft blank at the root or in a single editable first-level occurrence.",
    )
}

fn failed_join() -> PluginError {
    bad(
        "Не удалось подтвердить единое тело из заготовки и детали. Проверьте посадку: нужна общая площадь грани или объём пересечения, и обе детали должны добавлять материал.",
        "Could not verify one solid made from the blank and the generated part. Check seating for shared face area or volume overlap, with material contributed by both parts.",
    )
}

fn rows<'a>(v: &'a Value, key: &str) -> Result<&'a [Value]> {
    v[key]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| PluginError::Trap(format!("GearLab manufacturing: missing {key}")))
}

fn tree() -> Result<Value> {
    host("component.list", json!({"compact":true,"bodies":true}))
}

fn has_body(component: &Value, name: &str) -> bool {
    component["bodies"].as_array().is_some_and(|bodies| {
        bodies
            .iter()
            .any(|b| b.as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)))
    })
}

fn placement(tree: &Value, body: &str) -> Result<Placement> {
    let owners: Vec<_> = rows(tree, "components")?
        .iter()
        .filter(|c| has_body(c, body))
        .collect();
    let [owner] = owners.as_slice() else {
        return Err(invalid_stock());
    };
    if !owner["link"].is_null()
        || rows(owner, "bodies")?
            .iter()
            .filter(|b| b.as_str().is_some_and(|n| n.eq_ignore_ascii_case(body)))
            .count()
            != 1
        || !rows(owner, "bodies")?.iter().any(|b| b == body)
    {
        return Err(invalid_stock());
    }
    let component = owner["id"].as_u64().ok_or_else(invalid_stock)?;
    if component == 0 {
        return Ok(Placement {
            component,
            occurrence: None,
            state: Value::Null,
        });
    }
    let [occ] = rows(owner, "occurrences")? else {
        return Err(invalid_stock());
    };
    if occ["parent"] != 0 || owner["parent"] != 0 {
        return Err(invalid_stock());
    }
    let occurrence = occ["id"].as_u64().ok_or_else(invalid_stock)?;
    Ok(Placement {
        component,
        occurrence: Some(occurrence),
        state: occ.clone(),
    })
}

fn check_joints(owner: Option<u64>) -> Result<()> {
    let joints = host("joint.list", json!({"quiet":true}))?;
    let owner = owner.unwrap_or(0);
    // The host lists sides and named origins by occurrence, without exposing which
    // body each persistent snap is on. Conservatively protect that occurrence.
    if rows(&joints, "joints")?.iter().any(|j| {
        ["a", "b"].into_iter().any(|side| {
            let nested = &j[if side == "a" { "a_inside" } else { "b_inside" }];
            j[side] == owner && nested.as_array().is_none_or(Vec::is_empty)
                || nested
                    .as_array()
                    .is_some_and(|path| path.iter().any(|id| id == owner))
        })
    }) || rows(&joints, "origins")?
        .iter()
        .any(|o| o["occurrence"] == owner)
    {
        return Err(bad(
            "К заготовке или её владельцу относится существующая связь или начало соединения. Для объединения используйте отдельную модель заготовки.",
            "An existing joint or joint origin belongs to the blank's occurrence. Use a separate model of the blank for manufacturing.",
        ));
    }
    Ok(())
}

pub(super) fn target(
    v: &Value,
    att: &Attachment,
    roles: &[Option<&str>],
) -> Result<Option<Target>> {
    if !enabled(v) {
        return Ok(None);
    }
    require_attached(v)?;
    let token = design_token()?;
    let snapshot = v["attachment_revision"]
        .as_str()
        .and_then(|s| serde_json::from_str::<Value>(s).ok());
    if snapshot.as_ref() != Some(&token) {
        return Err(stale());
    }
    let Some([pick]) = v["join_target"].as_array().map(Vec::as_slice) else {
        return Err(bad(
            "В поле заготовки выберите ровно одну грань.",
            "Pick exactly one face in the shaft blank field.",
        ));
    };
    let kind = pick["type"].as_str().or_else(|| pick["kind"].as_str());
    let stock = pick["body"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(invalid_stock)?;
    let index = pick["index"]
        .as_u64()
        .filter(|_| kind == Some("face"))
        .ok_or_else(invalid_stock)?;

    let bodies = att.role_bodies();
    let candidates: Vec<_> = bodies
        .iter()
        .enumerate()
        .filter_map(|(i, name)| (name.as_deref() == Some(stock)).then_some(i))
        .collect();
    let [candidate] = candidates.as_slice() else {
        return Err(bad(
            "Заготовка должна однозначно совпадать с одной из баз. Выберите цилиндрическую грань или круглую кромку самой заготовки как базу вала.",
            "The blank must match exactly one shaft reference. Use a cylindrical face or a round rim of the blank as the shaft reference.",
        ));
    };
    let role = roles.get(*candidate).copied().flatten().ok_or_else(|| bad(
        "На этой базе нет детали для объединения. Выберите заготовку поддерживаемого входного вала.",
        "This reference has no joinable part. Pick the blank of the supported input shaft.",
    ))?;
    if roles.iter().filter(|r| **r == Some(role)).count() != 1 {
        return Err(invalid_stock());
    }
    let tree = tree()?;
    if tree["active"] != 0 || !rows(&tree, "pending_moves")?.is_empty() {
        return Err(invalid_stock());
    }
    let placement = placement(&tree, stock)?;
    let expected_path: Vec<_> = placement.occurrence.into_iter().collect();
    if pick
        .get("path")
        .is_some_and(|path| *path != json!(expected_path))
        || pick
            .get("occurrence")
            .is_some_and(|id| id.as_u64() != placement.occurrence.or(Some(0)))
        || rows(&tree, "components")?.iter().any(|c| has_body(c, role))
    {
        return Err(invalid_stock());
    }
    let faces = host("model.faces", json!({"body":stock}))?;
    if rows(&faces, "faces")?
        .iter()
        .filter(|f| f["index"] == index)
        .count()
        != 1
    {
        return Err(invalid_stock());
    }
    check_joints(placement.occurrence)?;
    let measurements = host("inspect.measure", json!({"bodies":[stock]}))?;
    let stock_geometry = solid(&measurements, stock).ok_or_else(invalid_stock)?;
    if design_token()? != token {
        return Err(stale());
    }
    Ok(Some(Target {
        stock: stock.into(),
        role: role.into(),
        placement,
        stock_geometry,
    }))
}

fn stale() -> PluginError {
    bad(
        "Документ изменился. Откройте форму заново и снова выберите базы и заготовку.",
        "The document changed. Reopen the form and pick the references and blank again.",
    )
}

#[derive(PartialEq)]
struct Solid {
    volume: f64,
    area: f64,
    min: [f64; 3],
    max: [f64; 3],
}

fn positive(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite() && *n > 0.)
}

fn point(v: &Value) -> Option<[f64; 3]> {
    let [x, y, z] = v.as_array()?.as_slice() else {
        return None;
    };
    let p = [x.as_f64()?, y.as_f64()?, z.as_f64()?];
    p.iter().all(|n| n.is_finite()).then_some(p)
}

fn solid(measured: &Value, name: &str) -> Option<Solid> {
    let mut matching = measured["bodies"]
        .as_array()?
        .iter()
        .filter(|b| b["name"] == name);
    let b = matching.next()?;
    if matching.next().is_some() || b["closed"] != true || b["kernel"]["shells"] != 1 {
        return None;
    }
    Some(Solid {
        volume: positive(&b["volume_mm3"])?,
        area: positive(&b["area_mm2"])?,
        min: point(&b["bbox"]["min"])?,
        max: point(&b["bbox"]["max"])?,
    })
}

fn overlap(target: &Target) -> Result<Option<f64>> {
    let result = host(
        "inspect.clearance",
        json!({
            "pairs":[[target.stock, target.role]],
            "clearance":CONTACT_MM * 10.,
            "min_volume":MIN_OVERLAP_MM3,
            "tolerance":CONTACT_MM,
        }),
    )?;
    if result["truncated"] != false || result["unchecked_count"] != 0 {
        return Err(bad(
            "SolidCraft не подтвердил контакт с заготовкой. Проверьте геометрию вала и осевой упор.",
            "SolidCraft could not check contact with the shaft blank. Check the shaft geometry and axial seat.",
        ));
    }
    match rows(&result, "overlaps")? {
        [one] if result["pairs_checked"] == 1 => positive(&one["volume_mm3"])
            .map(Some)
            .ok_or_else(failed_join),
        [] if result["pairs_checked"] == 1
            && matches!(rows(&result, "near")?, [one] if one["distance_mm"] == 0.) =>
        {
            Ok(None)
        }
        _ => Err(bad(
            "Между заготовкой и деталью нет подтверждённого контакта. Проверьте осевой упор.",
            "No contact was found between the blank and the generated part. Check the axial seat.",
        )),
    }
}

fn verifies_join(stock: &Solid, tool: &Solid, result: &Solid, shared_volume: Option<f64>) -> bool {
    // Match the native overlap independently. With face contact the volumes add, and
    // two faces' worth of shared area disappears from the external boundary.
    let combined = stock.volume + tool.volume;
    let vol_tol = (1e-5 * combined).max(MIN_OVERLAP_MM3);
    if result.volume <= stock.volume.max(tool.volume) + vol_tol
        || (result.volume - (combined - shared_volume.unwrap_or(0.))).abs() > vol_tol
    {
        return false;
    }
    let total_area = stock.area + tool.area;
    if shared_volume.is_none() && total_area - result.area <= (1e-6 * total_area).max(1e-6) {
        return false;
    }
    (0..3).all(|i| {
        let min = stock.min[i].min(tool.min[i]);
        let max = stock.max[i].max(tool.max[i]);
        let tol = (1e-5 * (max - min)).max(1e-5);
        (result.min[i] - min).abs() <= tol && (result.max[i] - max).abs() <= tol
    })
}

pub(super) fn finish(
    target: &Target,
    mut data: Value,
    progress: &mut Progress,
    is_preview: bool,
) -> Result<String> {
    if is_preview {
        return Err(PluginError::Trap(
            "Manufacturing preview cannot edit the document".into(),
        ));
    }
    let before = tree()?;
    if placement(&before, &target.stock)? != target.placement {
        return Err(invalid_stock());
    }
    placement(&before, &target.role)?;
    let measured = host(
        "inspect.measure",
        json!({"bodies":[target.stock,target.role]}),
    )?;
    let stock = solid(&measured, &target.stock).ok_or_else(invalid_stock)?;
    if stock != target.stock_geometry {
        return Err(invalid_stock());
    }
    let tool = solid(&measured, &target.role).ok_or_else(failed_join)?;
    let shared_volume = overlap(target)?;
    match target.placement.occurrence {
        Some(occurrence) => host(
            "component.activate",
            json!({
                "component":target.placement.component,"occurrence":occurrence,"path":[occurrence],
            }),
        )?,
        None => host("component.activate", json!({"component":0}))?,
    };
    let joined = host(
        "solid.combine",
        json!({
            "target":target.stock,"tools":[target.role],"name":"GearLab integral shaft",
            "operation":"join","keep_tools":false,"touching":"separate",
        }),
    )?;
    host("component.activate", json!({"component":0}))?;
    if joined["feature"].as_u64().is_none()
        || joined["changed_bodies"] != json!([target.stock])
        || joined["removed_bodies"] != json!([target.role])
        || joined["created_bodies"] != json!([])
        || !joined["warning"].is_null()
        || !joined["notice"].is_null()
    {
        return Err(failed_join());
    }
    let after = tree()?;
    if placement(&after, &target.stock)? != target.placement
        || rows(&after, "components")?
            .iter()
            .any(|c| has_body(c, &target.role))
    {
        return Err(failed_join());
    }
    let measured = host("inspect.measure", json!({"bodies":[target.stock]}))?;
    let result = solid(&measured, &target.stock).ok_or_else(failed_join)?;
    if !verifies_join(&stock, &tool, &result, shared_volume) {
        return Err(failed_join());
    }

    data["manufacturing"] = json!(true);
    data["target_body"] = json!(target.stock);
    data["role_body"] = json!(target.role);
    data["connected_solid"] = json!(true);
    data["geometry_generated"] = json!(true);
    data["motion_study"] = Value::Null;
    data["manufacturing_status"] = json!(tr(
        "Объединено в одно замкнутое тело. Анимация для режима изготовления не создана.",
        "Joined into one closed solid. Manufacturing mode creates no animation.",
    ));
    data["preview"] = json!(false);
    host("view.fit", json!({}))?;
    host("storage.set", json!({"document":data}))?;
    progress.complete(tr("готово", "done"));
    Ok(data.to_string())
}
