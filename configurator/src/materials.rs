//! Sourced material presets and static screening for homogeneous ductile metals.

use crate::spur::tr;
use crate::strength::{Assessment, Case};

pub const CATALOG: &str = "gearlab_metals_v2";
type Text = (&'static str, &'static str);
const YIELD_SOURCE: Text = (
    "ГОСТ 1050-2013, п. 7.1.17, табл. 4",
    "GOST 1050-2013, cl. 7.1.17, table 4",
);
const ELASTIC_SOURCE: Text = ("СП 16.13330.2017, табл. Б.1", "SP 16.13330.2017, table B.1");
pub const STATIC_METHOD: &str = "lewis_hertz_tresca_static_torque_reserve_v1";
pub const STATIC_CONTACT_SOURCE: &str =
    "Shigley 8th ed., Hertz Tutorial 3-19, Fig. 3-39; Johnson, Contact Mechanics, sec. 6.1";
pub const DEFAULT_TORQUE_RESERVE: f64 = 2.0;

const NOMINAL_STEEL_E_GPA: f64 = 206.0;
const NOMINAL_STEEL_NU: f64 = 0.30;
const HERTZ_LINE_SHEAR_RATIO: f64 = 0.30;

#[derive(Clone, Copy)]
pub struct Grade {
    pub id: &'static str,
    name: Text,
    pub condition: Text,
    pub props: Properties,
    pub elastic_source: Text,
    pub yield_source: Text,
}

impl Grade {
    pub fn display_text(self) -> (&'static str, &'static str, &'static str, &'static str) {
        (
            tr(self.name.0, self.name.1),
            tr(self.condition.0, self.condition.1),
            tr(self.elastic_source.0, self.elastic_source.1),
            tr(self.yield_source.0, self.yield_source.1),
        )
    }
}

const fn carbon(id: &'static str, name: Text, yield_mpa: f64) -> Grade {
    Grade {
        id,
        name,
        condition: ("нормализованный образец", "normalized specimen"),
        props: Properties {
            elastic_gpa: Some(NOMINAL_STEEL_E_GPA),
            poisson: Some(NOMINAL_STEEL_NU),
            yield_mpa: Some(yield_mpa),
        },
        elastic_source: ELASTIC_SOURCE,
        yield_source: YIELD_SOURCE,
    }
}

const fn preset(
    id: &'static str,
    name: Text,
    condition: Text,
    data: (f64, f64, Option<f64>),
    elastic_source: Text,
    yield_source: Text,
) -> Grade {
    Grade {
        id,
        name,
        condition,
        props: Properties {
            elastic_gpa: Some(data.0),
            poisson: Some(data.1),
            yield_mpa: data.2,
        },
        elastic_source,
        yield_source,
    }
}

const AS_CAST: Text = ("непрерывное литьё M07", "continuous casting M07");
const UNCONTROLLED_5949: Text = (
    "ГОСТ 5949-2018, п. 7.1.7: текучесть не нормирована",
    "GOST 5949-2018, cl. 7.1.7: yield strength is unspecified",
);
const BRONZE_PROOF: Text = (
    "CDA: есть предел при полном удлинении 0,5 %, не Rp0,2",
    "CDA: lists strength at 0.5% total extension, not Rp0.2",
);
const CONDITION_UNKNOWN: Text = ("состояние не задано", "condition unspecified");
const ENGINIGER_MARTENSITIC: Text = (
    "Enginiger: E при 20 °C; HighExpert: ν=0,29, оценка из диапазона 0,27–0,30",
    "Enginiger: E at 20 °C; HighExpert: ν=0.29, estimated from the range 0.27–0.30",
);
const T6_REFERENCE: Text = ("T6, справочные данные", "T6, reference data");
const GRADES: &[Grade] = &[
    carbon("steel20_n", ("Сталь 20", "Steel 20"), 245.0),
    carbon("steel35_n", ("Сталь 35", "Steel 35"), 315.0),
    carbon("steel40_n", ("Сталь 40", "Steel 40"), 335.0),
    carbon("steel45_n", ("Сталь 45", "Steel 45"), 355.0),
    carbon("steel50_n", ("Сталь 50", "Steel 50"), 375.0),
    preset(
        "ss20kh13_qt1",
        ("20Х13", "20Х13"),
        ("закалка и отпуск, вариант 1", "quenched and tempered, option 1"),
        (218.0, 0.29, Some(440.0)),
        ENGINIGER_MARTENSITIC,
        (
            "ГОСТ 5949-2018, табл. 3, вариант 1, образцы от заготовки ≤60 мм",
            "GOST 5949-2018, table 3, option 1, specimens from blanks ≤60 mm",
        ),
    ),
    preset(
        "ss30kh13",
        ("30Х13", "30Х13"),
        CONDITION_UNKNOWN,
        (216.0, 0.29, None),
        ENGINIGER_MARTENSITIC,
        UNCONTROLLED_5949,
    ),
    preset(
        "ss40kh13",
        ("40Х13", "40Х13"),
        CONDITION_UNKNOWN,
        (214.0, 0.29, None),
        (
            "Металлоторг: E при 20 °C; HighExpert: ν=0,29, оценка из диапазона 0,27–0,30",
            "Metallotorg: E at 20 °C; HighExpert: ν=0.29, estimated from the range 0.27–0.30",
        ),
        UNCONTROLLED_5949,
    ),
    preset(
        "ss12kh18n10t_q",
        ("12Х18Н10Т", "12Х18Н10Т"),
        ("закалка 1020–1100 °C", "quenched at 1020–1100 °C"),
        (198.0, 0.30, Some(196.0)),
        (
            "Enginiger: E при 20 °C; SCI P291 §2.2.2: типовое ν аустенитных сталей",
            "Enginiger: E at 20 °C; SCI P291 §2.2.2: typical ν for austenitic steels",
        ),
        (
            "ГОСТ 5949-2018, табл. 3, образцы от заготовки ≤60 мм",
            "GOST 5949-2018, table 3, specimens from blanks ≤60 mm",
        ),
    ),
    preset(
        "al6061_t6",
        ("Алюминий 6061-T6", "Aluminum 6061-T6"),
        T6_REFERENCE,
        (68.9, 0.33, Some(276.0)),
        ("ASM Material Data Sheet MA6061T6", "ASM Material Data Sheet MA6061T6"),
        ("ASM MA6061T6, типовое значение AA", "ASM MA6061T6, typical AA value"),
    ),
    preset(
        "al6082_t6",
        ("Алюминий 6082-T6", "Aluminum 6082-T6"),
        ("T6, профиль t≤5 мм", "T6, section t≤5 mm"),
        (70.0, 0.33, Some(250.0)),
        ("Euralliage 6082, T6", "Euralliage 6082, T6"),
        (
            "Hydro EN AW-6082, EN 755-2:2016, профиль t≤5 мм",
            "Hydro EN AW-6082, EN 755-2:2016, section t≤5 mm",
        ),
    ),
    preset(
        "al7075_t6",
        ("Алюминий 7075-T6", "Aluminum 7075-T6"),
        T6_REFERENCE,
        (71.7, 0.33, Some(503.0)),
        ("ASM Material Data Sheet MA7075T6", "ASM Material Data Sheet MA7075T6"),
        ("ASM MA7075T6, типовое значение AA", "ASM MA7075T6, typical AA value"),
    ),
    preset(
        "bronze_c93200",
        ("Бронза C93200", "Bronze C93200"),
        AS_CAST,
        (100.0, 0.35, None),
        (
            "CDA C93200: E≈100 ГПа; MakeItFrom: справочное ν",
            "CDA C93200: E≈100 GPa; MakeItFrom: reference ν",
        ),
        BRONZE_PROOF,
    ),
    preset(
        "bronze_c95400",
        ("Бронза C95400", "Bronze C95400"),
        AS_CAST,
        (106.9, 0.316, None),
        (
            "Atlas Bronze: E=15 500 ksi; MatWeb C95400 as cast: справочное ν",
            "Atlas Bronze: E=15 500 ksi; MatWeb C95400 as cast: reference ν",
        ),
        BRONZE_PROOF,
    ),
    preset(
        "ti_gr2_ann",
        ("Титан Grade 2", "Titanium Grade 2"),
        ("отжиг 700 °C, 2 ч", "annealed at 700 °C for 2 h"),
        (102.0, 0.34, Some(340.0)),
        ("ASM Material Data Sheet MTU021", "ASM Material Data Sheet MTU021"),
        ("ASM MTU021, данные отожжённого образца", "ASM MTU021, annealed specimen data"),
    ),
    preset(
        "ti_gr5_ann",
        ("Титан Grade 5 (Ti-6Al-4V)", "Titanium Grade 5 (Ti-6Al-4V)"),
        ("отожжённый пруток", "annealed bar"),
        (114.0, 0.33, Some(830.0)),
        ("ASM Material Data Sheet MTP644", "ASM Material Data Sheet MTP644"),
        ("ASM MTP644, данные отожжённого прутка", "ASM MTP644, annealed bar data"),
    ),
];

pub fn lookup(id: &str) -> Option<Grade> {
    GRADES.iter().copied().find(|grade| grade.id == id)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Properties {
    pub elastic_gpa: Option<f64>,
    pub poisson: Option<f64>,
    pub yield_mpa: Option<f64>,
}

#[derive(Clone, Copy, Default)]
pub struct Material {
    pub grade: Option<Grade>,
    pub overrides: Properties,
}

impl Material {
    pub fn resolved(self) -> Properties {
        let baseline = self.grade.map(|grade| grade.props).unwrap_or_default();
        Properties {
            elastic_gpa: self.overrides.elastic_gpa.or(baseline.elastic_gpa),
            poisson: self.overrides.poisson.or(baseline.poisson),
            yield_mpa: self.overrides.yield_mpa.or(baseline.yield_mpa),
        }
    }
}

pub fn static_contact_supported(poisson: [Option<f64>; 2]) -> bool {
    poisson == [Some(NOMINAL_STEEL_NU); 2]
}

pub fn static_case(materials: [Material; 2], target: f64) -> Case {
    let properties = materials.map(Material::resolved);
    let elastic_gpa = properties.map(|p| p.elastic_gpa);
    let poisson = properties.map(|p| p.poisson);
    let [pinion_yield, wheel_yield] = properties.map(|p| p.yield_mpa);
    // At a target torque multiplier n, bending grows by n and Hertz p0 by sqrt(n).
    let contact_limit = match (pinion_yield, wheel_yield) {
        (Some(p), Some(w)) if static_contact_supported(poisson) => {
            Some(p.min(w) / (2.0 * HERTZ_LINE_SHEAR_RATIO * target.sqrt()))
        }
        _ => None,
    };
    Case {
        elastic_gpa,
        poisson,
        limits_mpa: [
            pinion_yield.map(|limit| limit / target),
            wheel_yield.map(|limit| limit / target),
            contact_limit,
        ],
    }
}

pub struct StaticEstimate {
    pub torque_at_yield_nm: f64,
    pub torque_with_reserve_nm: f64,
    pub actual_reserve: f64,
}

pub fn static_estimate(
    assessment: &Assessment,
    torque_nm: f64,
    target: f64,
) -> Option<StaticEstimate> {
    let torque_with_reserve_nm = assessment.checks[assessment.governing?]
        .as_ref()?
        .torque_at_limit_nm?;
    let torque_at_yield_nm = torque_with_reserve_nm * target;
    Some(StaticEstimate {
        torque_at_yield_nm,
        torque_with_reserve_nm,
        actual_reserve: torque_at_yield_nm / torque_nm,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spur::{Input, Layout, solve};
    use crate::strength::{Status, assess};

    fn stock(id: &str) -> Material {
        Material {
            grade: Some(lookup(id).unwrap()),
            overrides: Properties::default(),
        }
    }

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
    }

    #[test]
    fn weakest_surface_limits_static_contact() {
        let case = static_case([stock("steel45_n"), stock("steel20_n")], 2.0);
        assert_eq!(case.elastic_gpa, [Some(206.0); 2]);
        assert_eq!(case.poisson, [Some(0.30); 2]);
        assert_eq!(case.limits_mpa[..2], [Some(177.5), Some(122.5)]);
        close(case.limits_mpa[2].unwrap(), 288.7352689845069);
    }

    #[test]
    fn stainless_without_qualified_yield_stays_unrated() {
        let case = static_case([stock("ss40kh13"); 2], 2.0);
        assert_eq!(case.elastic_gpa, [Some(214.0); 2]);
        assert_eq!(case.limits_mpa, [None; 3]);
        let aluminium = static_case([stock("al6061_t6"); 2], 2.0);
        assert_eq!(aluminium.limits_mpa, [Some(138.0), Some(138.0), None]);
    }

    #[test]
    fn manual_overrides_inherit_only_unedited_values() {
        let mut wheel = stock("steel45_n");
        wheel.overrides = Properties {
            elastic_gpa: Some(190.0),
            yield_mpa: Some(410.0),
            poisson: None,
        };
        let pair = [stock("steel45_n"), wheel];
        let case = static_case(pair, 1.5);
        assert_eq!(case.elastic_gpa, [Some(206.0), Some(190.0)]);
        assert_eq!(case.poisson, [Some(0.30); 2]);
        close(case.limits_mpa[1].unwrap(), 273.3333333333333);
        close(case.limits_mpa[2].unwrap(), 483.093810382238);

        wheel.overrides.poisson = Some(0.28);
        let case = static_case([pair[0], wheel], 1.5);
        assert_eq!(case.poisson[1], Some(0.28));
        assert_eq!(case.limits_mpa[2], None);
        let incomplete = static_case([pair[0], Material::default()], 2.0);
        assert_eq!(incomplete.limits_mpa, [Some(177.5), None, None]);
    }

    #[test]
    fn steel45_spur_has_same_torque_threshold_at_both_loads() {
        let data = Input {
            module: 2.0,
            layout: Layout::Teeth(24, 48),
            angle_deg: 20.0,
            addendum: 1.0,
            clearance: 0.25,
            width: 10.0,
            backlash: 0.0,
            torque: None,
        };
        let n = DEFAULT_TORQUE_RESERVE;
        let case = static_case([stock("steel45_n"); 2], n);
        for (torque_nm, status) in [
            (5.0, Status::WithinSuppliedLimits),
            (30.0, Status::LimitExceeded),
        ] {
            let input = Input {
                torque: Some(torque_nm),
                ..data
            };
            let assessment = assess(input, &solve(input).unwrap(), case);
            assert_eq!(assessment.status, status);
            assert_eq!(assessment.governing, Some(2));
            let estimate = static_estimate(&assessment, torque_nm, n).unwrap();
            close(estimate.torque_with_reserve_nm, 5.995797758628924);
            close(estimate.torque_at_yield_nm, 11.991595517257847);
        }
    }
}
