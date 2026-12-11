//! Blank sizing, not a tooth bending, rim fracture, web or hub rating.

#[derive(Clone, Copy, Debug)]
pub(crate) struct Requirement {
    pub module_for_sizing_mm: f64,
    pub uses_transverse_bound: bool,
    pub minimum_mm: f64,
}

impl Requirement {
    /// Use actual mean pitch diameters, not the nominal outer diameters.
    /// `None` means the two member-specific hypoid spiral angles are not known.
    pub(crate) fn for_pair(
        teeth: [u32; 2],
        mean_diameters_mm: [f64; 2],
        common_mean_spiral_rad: Option<f64>,
    ) -> Option<Self> {
        if teeth.contains(&0) || mean_diameters_mm.iter().any(|d| !d.is_finite() || *d <= 0.) {
            return None;
        }
        let transverse = (mean_diameters_mm[0] / f64::from(teeth[0]))
            .max(mean_diameters_mm[1] / f64::from(teeth[1]));
        let module = match common_mean_spiral_rad {
            Some(beta) if beta.is_finite() && beta.abs() < std::f64::consts::FRAC_PI_2 => {
                transverse * beta.cos()
            }
            Some(_) => return None,
            // m_mn,i = d_m,i / z_i * cos(beta_m,i) <= d_m,i / z_i.
            None => transverse,
        };
        let minimum_mm = (3.5 * module).max(3.);
        (module.is_finite() && module > 0. && minimum_mm.is_finite()).then_some(Self {
            module_for_sizing_mm: module,
            uses_transverse_bound: common_mean_spiral_rad.is_none(),
            minimum_mm,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spiral_example_uses_mean_normal_not_outer_transverse_module() {
        // ISO/TR 23509-2:2026, Annex A, Table A.1. Zero offset, shaft angle 90 deg.
        let delta2 = 39_f64.atan2(14.);
        let dm2 = 176.893 - 25.4 * delta2.sin();
        let r = Requirement::for_pair([14, 39], [dm2 * 14. / 39., dm2], Some(35_f64.to_radians()))
            .unwrap();
        assert!(!r.uses_transverse_bound);
        assert!((r.module_for_sizing_mm - 3.2133).abs() < 0.0001);
        assert!((r.minimum_mm - 11.2466).abs() < 0.0001);
    }

    #[test]
    fn enforces_absolute_floor_and_bounds_both_hypoid_members_without_guessing_angles() {
        let small = Requirement::for_pair([20, 40], [10., 20.], Some(0.)).unwrap();
        assert_eq!(small.minimum_mm, 3.);
        for ((d1, d2), max_mt) in [((40., 100.), 2.5), ((60., 80.), 3.)] {
            let r = Requirement::for_pair([20, 40], [d1, d2], None).unwrap();
            assert!(r.uses_transverse_bound);
            assert_eq!(r.module_for_sizing_mm, max_mt);
            assert_eq!(r.minimum_mm, 3.5 * max_mt);
        }
        assert!(Requirement::for_pair([20, 0], [1., 2.], None).is_none());
        assert!(Requirement::for_pair([20, 40], [1., f64::NAN], None).is_none());
        assert!(Requirement::for_pair([20, 40], [1., 2.], Some(f64::INFINITY)).is_none());
    }
}
