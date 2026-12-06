//! Nominal standards diagnostics, independent of draft CAD geometry.
use crate::{bevel, worm};
use serde_json::{Value, json};
use std::f64::consts::PI;

pub(super) fn straight_bevel(spec: bevel::Input, reference: &bevel::Reference) -> Value {
    let applies = spec.outer_module > 1.0 && (10.0..=170.0).contains(&spec.shaft_angle_deg);
    let max_width = (0.30 * reference.outer_distance).min(10.0 * spec.outer_module);
    let exceeds = spec.face_width - max_width > 1e-9;
    json!({
        "mode": "advisory_only",
        "face_width": {
            "document": "ГОСТ 19624-74", "clause": "табл. 2, строка 3",
            "field": "face_width_mm", "kind": "recommendation",
            "scope": "Наружные прямозубые конические колёса с пропорционально понижающимися зубьями, mₑ > 1 мм, угол осей 10–170°.",
            "status": if !applies { "out_of_scope" } else if exceeds { "above_recommendation" } else { "within_recommendation" },
            "actual_mm": spec.face_width, "recommended_max_mm": applies.then_some(max_width)
        }
    })
}

pub(super) fn za(spec: worm::Input, reference: &worm::Reference) -> Value {
    let m = spec.axial_module;
    let gamma = reference.lead_angle_deg.to_radians();
    let c1 = if reference.lead_angle_deg >= 26.565 {
        0.2 * gamma.cos()
    } else {
        0.2
    };
    let alpha = spec.axial_pressure_angle_deg;
    let z2 = f64::from(spec.wheel_teeth);
    let x_min = 1.0 - z2 * alpha.to_radians().sin().powi(2) / 2.0;
    let x_max = 0.05 * z2 - 0.64 + 1.0 - 0.024 * alpha;
    json!({
        "mode": "advisory_only",
        "nominal_za": {
            "document": "ГОСТ 19036-94", "clause": "табл. 1, п. 4.4",
            "scope": "Номинальный исходный контур ZA, 90°, осевой модуль 1–25 мм; не размеры черновика CAD.",
            "axial_pressure_angle_deg": 20.0, "addendum_mm": m, "dedendum_mm": (1.0 + c1) * m,
            "root_clearance_worm_mm": c1 * m, "root_clearance_wheel_mm": 0.2 * m,
            "worm_root_diameter_mm": spec.worm_ref_diameter - 2.0 * (1.0 + c1) * m,
            "basic_profile_thickness_mm": PI * m / 2.0, "basic_profile_fillet_radius_mm": 0.3 * m
        },
        "profile_shift": {
            "document": "ГОСТ 19650-97", "clause": "табл. 2, строки 10–11",
            "scope": format!("По фактическому осевому углу ZA ({alpha:.3}°); номинальный контур ГОСТ — 20°. Не проверка поверхности CAD."),
            "actual": 0.0, "minimum_no_undercut": x_min, "maximum_no_pointing": x_max,
            "status": if x_min <= 0.0 && x_max >= 0.0 { "within_calculated_limits" } else { "outside_calculated_limits" }
        },
        "threaded_length": {
            "document": "ГОСТ 19650-97", "clause": "табл. 2, строка 20 и прил. А, табл. А.2",
            "field": "worm_length_mm", "status": "manual_review",
            "reason": "Формула и пример расходятся; минимум и технологический сбег автоматически не назначаются."
        }
    })
}

pub(super) fn cylindrical(width: f64, center: f64) -> Value {
    const SERIES: [f64; 12] = [
        0.100, 0.125, 0.160, 0.200, 0.250, 0.315, 0.400, 0.500, 0.630, 0.800, 1.0, 1.25,
    ];
    let coefficient = width / center;
    let nearest = SERIES
        .into_iter()
        .min_by(|a, b| (a - coefficient).abs().total_cmp(&(b - coefficient).abs()))
        .unwrap();
    json!({
        "mode": "advisory_only",
        "face_width": {
            "document": "ГОСТ 2185-66, изм. 1–3", "clause": "п. 4",
            "field": "width_mm", "status": "reference_only",
            "scope": "Ряд для внешних передач редукторов/ускорителей в области ГОСТ. Общая ширина включает канавку шеврона. Округление Ra20 и соответствие редуктора не проверены.",
            "coefficient": coefficient, "nearest_series_coefficient": nearest
        }
    })
}
