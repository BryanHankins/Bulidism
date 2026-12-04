//! Data-driven advisory rules. Rule text is NOT stored (ICC copyright);
//! only parameters + citation. Output is advisory, never "compliant".
use bim_core::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "check", rename_all = "snake_case")]
pub enum Check {
    /// Doors are modelled by leaf width; clear width = leaf - `leaf_to_clear_deduction_m`
    /// (stop + leaf thickness when open 90 degrees). Required, not defaulted: rule
    /// fields can't deny unknown keys (flatten), so a misspelt optional key would
    /// silently become 0.
    EgressDoorMinWidth {
        min_clear_width_m: f32,
        leaf_to_clear_deduction_m: f32,
        /// Interior doors within a dwelling unit are not checked (the unit is assumed not
        /// required to be accessible).
        #[serde(default)]
        exempt_within_dwelling_unit: bool,
    },
    /// Door opening height; `min_height_m_dwelling` for doors within a dwelling unit.
    DoorMinHeight {
        min_height_m: f32,
        #[serde(default)]
        min_height_m_dwelling: Option<f32>,
    },
    /// Riser, tread and width of each flight. Width: `min_width_m`, or `min_width_m_low_load`
    /// where the story the stair arrives at has an occupant load of at most
    /// `low_load_max_occupants`.
    StairGeometry {
        max_riser_m: f32,
        min_riser_m: f32,
        min_tread_m: f32,
        min_width_m: f32,
        #[serde(default)]
        min_width_m_low_load: Option<f32>,
        #[serde(default)]
        low_load_max_occupants: Option<u32>,
        /// Riser and tread limits for stairs within a dwelling unit.
        #[serde(default)]
        dwelling: Option<StairDwelling>,
    },
    /// Single door leaf wider than `max_leaf_width_m`.
    DoorMaxLeafWidth { max_leaf_width_m: f32 },
    /// Vertical rise of one stair flight above `max_rise_m` (a landing is required).
    StairMaxRisePerFlight { max_rise_m: f32 },
    /// Ramp slope steeper than 1:`min_run_per_rise`, or a single run rising more than `max_rise_m`.
    RampSlope {
        min_run_per_rise: f32,
        max_rise_m: f32,
        min_width_m: f32,
    },
    /// Exit access travel distance: the longest walk from a room of `occupancy` to the nearest
    /// exit, around walls and through doors (see `bim_egress`). Rooms with no plan shape are
    /// not checked; a room with no walking route to an exit is flagged.
    TravelDistance {
        occupancy: Occupancy,
        max_m: f32,
        max_m_sprinklered: f32,
    },
    /// Common path of egress travel: walked before two routes to distinct exits that share no
    /// room are available. `max_m_low_load` applies at or below `low_load_max_occupants`
    /// (the room's occupant load) when not sprinklered.
    CommonPath {
        occupancy: Occupancy,
        max_m: f32,
        max_m_sprinklered: f32,
        #[serde(default)]
        low_load_max_occupants: Option<u32>,
        #[serde(default)]
        max_m_low_load: Option<f32>,
    },
    /// Exit separation: where a room needs two exit access doorways (occupant load over its
    /// occupancy's single-exit limit), or a story needs two exits (load over the code
    /// summary's single-exit screen), the two farthest apart must be at least `fraction`
    /// (`fraction_sprinklered` when sprinklered) of the area's maximum overall diagonal apart,
    /// measured between door edges. Uses the plan; rooms with no shape are not checked.
    ExitSeparation {
        fraction: f32,
        fraction_sprinklered: f32,
    },
    /// Emergency escape and rescue opening (IRC R310): every sleeping room needs a door to
    /// outside, or a window to outside whose opening is at least `min_area_m2`
    /// (`min_area_grade_m2` on the lowest story), `min_width_m` wide and `min_height_m` high,
    /// with its sill at most `max_sill_m` above the floor. Windows are measured by their frame
    /// opening, which is larger than the net clear opening, so a failure is certain and a pass
    /// still needs the window's clear opening checked.
    EscapeOpening {
        min_area_m2: f32,
        min_area_grade_m2: f32,
        min_width_m: f32,
        min_height_m: f32,
        max_sill_m: f32,
    },
    /// Egress door (IRC R311.2): each dwelling unit (or the building, without units) needs a
    /// door to outside giving `min_clear_width_m` (leaf less `leaf_to_clear_deduction_m`) and
    /// `min_height_m`.
    DwellingEgressDoor {
        min_clear_width_m: f32,
        min_height_m: f32,
        leaf_to_clear_deduction_m: f32,
    },
    /// Natural light (IRC R303.1): window area to outside of each habitable room at least
    /// `min_glazing_fraction` of its floor area. (Artificial light may substitute: advisory.)
    NaturalLight { min_glazing_fraction: f32 },
    /// Habitable room size (IRC R304): at least `min_area_m2` and `min_dimension_m` in every
    /// horizontal direction; kitchens excepted.
    HabitableRoomSize {
        min_area_m2: f32,
        min_dimension_m: f32,
    },
    /// Ceiling height (IRC R305): habitable rooms, halls, laundry and utility rooms at least
    /// `min_height_m`, bathrooms `min_height_bathroom_m`. Rooms with no known height are not
    /// checked.
    CeilingHeight {
        min_height_m: f32,
        min_height_bathroom_m: f32,
    },
    /// Occupant load = area / factor; spaces over the single-exit limit with one exit are flagged.
    OccupantLoadExits {
        occupancy: Occupancy,
        area_per_occupant_m2: f32,
        max_occupants_single_exit: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StairDwelling {
    pub max_riser_m: f32,
    pub min_tread_m: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub id: String,
    /// e.g. "IBC 2024 §1010.1.1" — citation only, no code text.
    pub cite: String,
    pub severity: Severity,
    /// Per-rule provenance: date + source the parameters were checked against, or None if unverified.
    #[serde(default)]
    pub verified: Option<String>,
    #[serde(flatten)]
    pub check: Check,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSet {
    pub id: String,
    pub jurisdiction: String,
    pub code_edition: String,
    /// Date the parameters were last verified against the primary source, or "unverified".
    pub verified: String,
    pub reviewer: Option<String>,
    pub rules: Vec<Rule>,
    /// Parameters for the code analysis sheet (egress capacity, exits per story, plumbing).
    #[serde(default)]
    pub code_summary: Option<CodeSummaryParams>,
}

/// `[up to N occupants (None = no limit), value]` tiers.
pub type Tiers = Vec<(Option<u32>, u32)>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeSummaryParams {
    /// Provenance of these parameters.
    pub verified: String,
    pub cite_exits: String,
    pub cite_capacity: String,
    pub cite_plumbing: String,
    /// Minimum exits per story by occupant load, e.g. [[500,2],[1000,3],[null,4]].
    pub exits_by_occupant_load: Tiers,
    /// Stories at or below this load may qualify for a single exit (not evaluated); no
    /// exit-count finding is raised for them.
    pub single_exit_screen_load: u32,
    pub stair_m_per_occupant: f32,
    pub other_m_per_occupant: f32,
    /// Factors when sprinklered throughout with an emergency voice/alarm system.
    pub stair_m_per_occupant_reduced: f32,
    pub other_m_per_occupant_reduced: f32,
    #[serde(default)]
    pub plumbing: Vec<PlumbingRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlumbingRow {
    pub occupancy: Occupancy,
    pub fixture: String,
    /// `[up to N occupants, 1 fixture per M occupants]`, applied in order to the remaining load;
    /// ratios are summed and the total rounded up.
    #[serde(default)]
    pub per: Tiers,
    /// Minimum count whenever the occupancy is present (e.g. 1 service sink).
    #[serde(default)]
    pub min: u32,
    /// Ratio applies to each sex, with the load split in half.
    #[serde(default)]
    pub per_sex: bool,
    pub verified: String,
}

impl CodeSummaryParams {
    /// Minimum exits for a story's occupant load (0 when nobody is on it).
    pub fn exits_required(&self, load: u32) -> u32 {
        if load == 0 {
            return 0;
        }
        self.exits_by_occupant_load
            .iter()
            .find(|(max, _)| match max {
                None => true,
                Some(m) => load <= *m,
            })
            .map(|(_, n)| *n)
            .unwrap_or(2)
    }
}

impl PlumbingRow {
    /// Fixtures required per group (each sex when `per_sex`, else the whole load).
    pub fn per_group(&self, load: u32) -> u32 {
        if load == 0 {
            return 0;
        }
        let served = if self.per_sex {
            load as f32 / 2.0
        } else {
            load as f32
        };
        let (mut left, mut prev, mut ratio) = (served, 0.0f32, 0.0f32);
        for (upto, per) in &self.per {
            if left <= 0.0 || *per == 0 {
                break;
            }
            let span = upto.map_or(left, |u| (u as f32 - prev).min(left));
            ratio += span / *per as f32;
            left -= span;
            prev = upto.map_or(prev, |u| u as f32);
        }
        ((ratio - 1e-6).ceil().max(0.0) as u32).max(self.min)
    }

    /// Total fixtures for `load` occupants (both sexes when `per_sex`).
    pub fn required(&self, load: u32) -> u32 {
        self.per_group(load) * if self.per_sex { 2 } else { 1 }
    }
}
/// What kind of quantity a finding measured (drives display units).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Measure {
    /// metres
    Length,
    /// run per unit rise, e.g. 12 for 1:12
    Ratio,
    Count,
    /// square metres
    Area,
    /// a fraction, 0.08 = 8%
    Fraction,
}

/// Whether the limit is a minimum (measured must be at least it) or a maximum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Bound {
    Min,
    Max,
}

/// One finding. `message` is the human sentence; the structured fields carry the same
/// facts for reports and issue exchange (BCF): what was checked, the measured value and
/// the limit it fails. Findings are failures only; passing checks produce none.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Advisory {
    pub rule_id: String,
    pub cite: String,
    pub severity: Severity,
    pub subject: String,
    pub message: String,
    /// The element the finding is about (None for spaces and project-level findings).
    pub element: Option<ElementId>,
    /// What was measured, e.g. "egress door clear width".
    pub check: Option<String>,
    pub measured: Option<f64>,
    pub limit: Option<f64>,
    pub bound: Option<Bound>,
    pub measure: Option<Measure>,
}

impl Advisory {
    /// A finding with no structured measurement (project-level notices).
    pub fn note(rule_id: &str, severity: Severity, subject: String, message: String) -> Self {
        Advisory {
            rule_id: rule_id.into(),
            cite: String::new(),
            severity,
            subject,
            message,
            element: None,
            check: None,
            measured: None,
            limit: None,
            bound: None,
            measure: None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RuleError {
    #[error("rule file: {0}")]
    Parse(#[from] serde_json::Error),
}

/// Distinct referenced doors that are actually marked egress.
/// Takes any `Lookup`; pass a `ProjectIndex` when counting for every space.
pub fn egress_exits<L: Lookup + ?Sized>(p: &L, s: &Space) -> usize {
    let mut ids: Vec<ElementId> = s
        .egress_doors
        .iter()
        .copied()
        .filter(|d| {
            matches!(
                p.get(*d).map(|e| &e.kind),
                Ok(ElementKind::Door {
                    is_egress: true,
                    ..
                })
            )
        })
        .collect();
    ids.sort_by_key(|d| d.0);
    ids.dedup();
    ids.len()
}

/// Exits from space `i` (index into `p.spaces`): its exit access doors found on the plan when
/// the egress analysis covered it, else the egress doors assigned to it by hand. The flag says
/// which: true = from the plan. Takes the project's index (built once by the caller) so that
/// calling it for every space stays linear.
pub fn room_exits(
    ix: &ProjectIndex,
    i: usize,
    egress: Option<&bim_egress::Analysis>,
) -> (usize, bool) {
    match egress.and_then(|a| a.spaces.get(i)).filter(|e| e.analyzed) {
        Some(e) => (e.exit_access_doors.len(), true),
        None => (egress_exits(ix, &ix.project.spaces[i]), false),
    }
}

/// Clear width an egress door gives: one leaf less the stop/leaf deduction; for a pair, one
/// of its leaves (the code asks that one leaf alone gives the clear width); for an opening
/// with no door, all of it.
pub fn leaf_clear_width(width: f32, leaves: u32, deduction: f32) -> f32 {
    match leaves {
        0 => width,
        n => (width / n as f32 - deduction).max(0.0),
    }
}

/// The lowest level holding an occupied space (the "grade floor" for escape openings).
fn lowest_occupied_level(p: &Project) -> Option<LevelId> {
    p.levels
        .iter()
        .filter(|l| {
            p.spaces
                .iter()
                .any(|s| s.level == Some(l.id) && s.occupancy != Occupancy::Unoccupied)
        })
        .min_by(|a, b| a.elevation_m.total_cmp(&b.elevation_m))
        .map(|l| l.id)
}

impl RuleSet {
    pub fn from_json(s: &str) -> Result<Self, RuleError> {
        Ok(serde_json::from_str(s)?)
    }

    /// Area per occupant (m²) for an occupancy, from its occupant-load rule if the set has one.
    pub fn occupant_factor(&self, occ: Occupancy) -> Option<f32> {
        self.rules.iter().find_map(|r| match r.check {
            Check::OccupantLoadExits {
                occupancy,
                area_per_occupant_m2,
                ..
            } if occupancy == occ && area_per_occupant_m2 > 0.0 => Some(area_per_occupant_m2),
            _ => None,
        })
    }

    /// Most occupants a room of this occupancy may have with a single exit, from its
    /// occupant-load rule.
    pub fn single_exit_limit(&self, occ: Occupancy) -> Option<u32> {
        self.rules.iter().find_map(|r| match r.check {
            Check::OccupantLoadExits {
                occupancy,
                max_occupants_single_exit,
                ..
            } if occupancy == occ => Some(max_occupants_single_exit),
            _ => None,
        })
    }

    /// Leaf-to-clear deduction used by the egress door rule (0 if the set has none).
    pub fn door_clear_deduction(&self) -> f32 {
        self.rules
            .iter()
            .find_map(|r| match r.check {
                Check::EgressDoorMinWidth {
                    leaf_to_clear_deduction_m,
                    ..
                } => Some(leaf_to_clear_deduction_m),
                _ => None,
            })
            .unwrap_or(0.0)
    }

    /// Whether any rule needs the egress analysis (`bim_egress::analyze`).
    pub fn needs_egress(&self) -> bool {
        self.rules.iter().any(|r| {
            matches!(
                r.check,
                Check::TravelDistance { .. }
                    | Check::EscapeOpening { .. }
                    | Check::DwellingEgressDoor { .. }
                    | Check::NaturalLight { .. }
                    | Check::CommonPath { .. }
                    | Check::DoorMinHeight { .. }
                    | Check::EgressDoorMinWidth { .. }
                    | Check::StairGeometry { .. }
                    | Check::ExitSeparation { .. }
                    | Check::OccupantLoadExits { .. }
            )
        })
    }

    pub fn evaluate(&self, p: &Project) -> Vec<Advisory> {
        let egress = self.needs_egress().then(|| bim_egress::analyze(p));
        self.evaluate_with(p, egress.as_ref())
    }

    /// `evaluate` with an egress analysis already made (the report pipeline shares one).
    /// Travel-distance and common-path rules are skipped without it.
    pub fn evaluate_with(
        &self,
        p: &Project,
        egress: Option<&bim_egress::Analysis>,
    ) -> Vec<Advisory> {
        let mut out = Vec::new();
        // door rules skip doors inside one room (toilet stalls, cupboards): not on any route
        // and, where rooms are modelled, doors with no room on either side (site gates):
        // readiness lists those as unchecked
        let rooms_known = egress.is_some_and(|a| a.spaces.iter().any(|s| s.analyzed));
        // the dwelling unit a door or stair is entirely within (dwelling-unit exceptions)
        // hashed once: these are asked for every element
        let units = egress.map(|a| a.units_within(p)).unwrap_or_default();
        let in_unit = |id: ElementId| units.get(&id).copied().flatten();
        let off_route: HashSet<ElementId> = egress
            .map(|a| {
                let unlinked = a
                    .doors
                    .iter()
                    .filter(|d| rooms_known && d.sides == [None, None])
                    .map(|d| d.id);
                a.internal_doors.iter().copied().chain(unlinked).collect()
            })
            .unwrap_or_default();
        let on_route = |id: ElementId| !off_route.contains(&id);
        let ix = std::cell::OnceCell::new();
        // findings with no measured value (the `fail` closure holds `out`)
        let mut unmeasured = Vec::new();
        for r in &self.rules {
            // one failed check: subject, element, what, measured, bound, limit, kind, sentence
            let mut fail = |subject: &str,
                            element: Option<ElementId>,
                            check: &str,
                            measured: f32,
                            bound: Bound,
                            limit: f32,
                            measure: Measure,
                            message: String| {
                out.push(Advisory {
                    rule_id: r.id.clone(),
                    cite: r.cite.clone(),
                    severity: r.severity,
                    subject: subject.to_string(),
                    message,
                    element,
                    check: Some(check.into()),
                    measured: Some(measured as f64),
                    limit: Some(limit as f64),
                    bound: Some(bound),
                    measure: Some(measure),
                })
            };
            use Bound::{Max, Min};
            use Measure::{Area, Count, Fraction, Length, Ratio};
            match &r.check {
                Check::EgressDoorMinWidth {
                    min_clear_width_m: lim,
                    leaf_to_clear_deduction_m: ded,
                    exempt_within_dwelling_unit,
                } => {
                    for e in p
                        .elements
                        .iter()
                        .filter(|e| !(*exempt_within_dwelling_unit && in_unit(e.id).is_some()))
                    {
                        if let ElementKind::Door {
                            width,
                            is_egress: true,
                            leaves,
                            ..
                        } = e.kind
                        {
                            // a pair: one leaf must give the clear width; an opening: all of it
                            let clear = leaf_clear_width(width, leaves, *ded);
                            let how = match leaves {
                                0 => format!("opening {width:.3} m"),
                                1 => format!("leaf {width:.3} m - {ded:.3} m"),
                                n => format!(
                                    "one of {n} leaves {:.3} m - {ded:.3} m",
                                    width / n as f32
                                ),
                            };
                            if clear < *lim {
                                fail(
                                    &e.name,
                                    Some(e.id),
                                    "egress door clear width",
                                    clear,
                                    Min,
                                    *lim,
                                    Length,
                                    format!(
                                        "egress door clear width {clear:.3} m ({how}) < {lim:.3} m"
                                    ),
                                );
                            }
                        }
                    }
                }
                Check::DoorMinHeight {
                    min_height_m,
                    min_height_m_dwelling,
                } => {
                    for e in p.elements.iter().filter(|e| on_route(e.id)) {
                        if let ElementKind::Door { height, .. } = e.kind {
                            let unit = in_unit(e.id);
                            let (lim, why) = match (unit, min_height_m_dwelling) {
                                (Some(u), Some(d)) => (*d, format!(" (within dwelling unit {u})")),
                                _ => (*min_height_m, String::new()),
                            };
                            if height < lim {
                                fail(
                                    &e.name,
                                    Some(e.id),
                                    "door height",
                                    height,
                                    Min,
                                    lim,
                                    Length,
                                    format!("door height {height:.3} m < {lim:.3} m{why}"),
                                );
                            }
                        }
                    }
                }
                Check::DoorMaxLeafWidth {
                    max_leaf_width_m: lim,
                } => {
                    for e in p.elements.iter().filter(|e| on_route(e.id)) {
                        if let ElementKind::Door { width, leaves, .. } = e.kind {
                            let leaf = width / leaves.max(1) as f32;
                            if leaves > 0 && leaf > *lim {
                                fail(
                                    &e.name,
                                    Some(e.id),
                                    "door leaf width",
                                    leaf,
                                    Max,
                                    *lim,
                                    Length,
                                    format!("door leaf width {leaf:.3} m > {lim:.3} m"),
                                );
                            }
                        }
                    }
                }
                Check::StairMaxRisePerFlight { max_rise_m: lim } => {
                    for e in &p.elements {
                        if let ElementKind::Stair { total_rise, .. } = e.kind {
                            if total_rise > *lim {
                                fail(&e.name, Some(e.id), "flight rise between landings", total_rise, Max, *lim, Length,
                                    format!("flight rise {total_rise:.3} m > {lim:.3} m without a landing"));
                            }
                        }
                    }
                }
                Check::StairGeometry {
                    max_riser_m,
                    min_riser_m,
                    min_tread_m,
                    min_width_m,
                    min_width_m_low_load,
                    low_load_max_occupants,
                    dwelling,
                } => {
                    for e in &p.elements {
                        let ElementKind::Stair {
                            run_length,
                            total_rise,
                            width,
                            riser_count,
                            ..
                        } = e.kind
                        else {
                            continue;
                        };
                        if riser_count == 0 {
                            fail(
                                &e.name,
                                Some(e.id),
                                "riser count",
                                0.0,
                                Min,
                                1.0,
                                Count,
                                "stair has zero risers".into(),
                            );
                            continue;
                        }
                        let riser = total_rise / riser_count as f32;
                        let tread = run_length / riser_count.saturating_sub(1).max(1) as f32;
                        // within a dwelling unit: the unit's riser and tread limits
                        let unit = in_unit(e.id);
                        let (max_riser_m, min_tread_m, within) = match (unit, dwelling) {
                            (Some(u), Some(d)) => (
                                &d.max_riser_m,
                                &d.min_tread_m,
                                format!(" (within dwelling unit {u})"),
                            ),
                            _ => (max_riser_m, min_tread_m, String::new()),
                        };
                        let range = format!(
                            "riser {riser:.3} m outside [{min_riser_m:.3}, {max_riser_m:.3}]{within}"
                        );
                        if riser > *max_riser_m {
                            fail(
                                &e.name,
                                Some(e.id),
                                "riser height",
                                riser,
                                Max,
                                *max_riser_m,
                                Length,
                                range,
                            );
                        } else if riser < *min_riser_m {
                            fail(
                                &e.name,
                                Some(e.id),
                                "riser height",
                                riser,
                                Min,
                                *min_riser_m,
                                Length,
                                range,
                            );
                        }
                        if tread < *min_tread_m {
                            fail(
                                &e.name,
                                Some(e.id),
                                "tread depth",
                                tread,
                                Min,
                                *min_tread_m,
                                Length,
                                format!("tread {tread:.3} m < {min_tread_m:.3} m{within}"),
                            );
                        }
                        // the story the stair serves: the first level at or above its head
                        let top = match e.kind {
                            ElementKind::Stair {
                                base, total_rise, ..
                            } => base.y + total_rise,
                            _ => 0.0,
                        };
                        let served = p
                            .levels
                            .iter()
                            .filter(|l| l.elevation_m >= top - 0.35)
                            .min_by(|a, b| a.elevation_m.total_cmp(&b.elevation_m));
                        let served_load: Option<u32> = served.map(|l| {
                            p.spaces
                                .iter()
                                .filter(|s| s.level == Some(l.id))
                                .filter_map(|s| {
                                    self.occupant_factor(s.occupancy)
                                        .map(|f| (s.area_m2() / f).ceil() as u32)
                                })
                                .sum()
                        });
                        let (min_w, why) =
                            match (min_width_m_low_load, low_load_max_occupants, served_load) {
                                (Some(w), Some(n), Some(l)) if l <= *n => {
                                    (*w, format!(" (occupant load {l} served)"))
                                }
                                (_, _, Some(l)) => {
                                    (*min_width_m, format!(" (occupant load {l} served)"))
                                }
                                _ => (*min_width_m, String::new()),
                            };
                        if width < min_w {
                            fail(
                                &e.name,
                                Some(e.id),
                                "stair width",
                                width,
                                Min,
                                min_w,
                                Length,
                                format!("stair width {width:.3} m < {min_w:.3} m{why}"),
                            );
                        }
                    }
                }
                Check::RampSlope {
                    min_run_per_rise,
                    max_rise_m,
                    min_width_m,
                } => {
                    for e in &p.elements {
                        let ElementKind::Ramp {
                            run_length,
                            rise,
                            width,
                            ..
                        } = e.kind
                        else {
                            continue;
                        };
                        if rise > 0.0 && run_length / rise < *min_run_per_rise {
                            let slope = run_length / rise;
                            fail(
                                &e.name,
                                Some(e.id),
                                "ramp slope (run per unit rise)",
                                slope,
                                Min,
                                *min_run_per_rise,
                                Ratio,
                                format!(
                                    "ramp slope 1:{slope:.1} steeper than 1:{min_run_per_rise:.0}"
                                ),
                            );
                        }
                        if rise > *max_rise_m {
                            fail(
                                &e.name,
                                Some(e.id),
                                "ramp rise per run",
                                rise,
                                Max,
                                *max_rise_m,
                                Length,
                                format!("ramp rise {rise:.3} m > {max_rise_m:.3} m per run"),
                            );
                        }
                        if width < *min_width_m {
                            fail(
                                &e.name,
                                Some(e.id),
                                "ramp width",
                                width,
                                Min,
                                *min_width_m,
                                Length,
                                format!("ramp width {width:.3} m < {min_width_m:.3} m"),
                            );
                        }
                    }
                }
                Check::TravelDistance {
                    occupancy,
                    max_m,
                    max_m_sprinklered,
                } => {
                    let Some(eg) = egress else { continue };
                    let spr = p.building.sprinklered;
                    let lim = if spr { *max_m_sprinklered } else { *max_m };
                    let how = if spr {
                        "sprinklered"
                    } else {
                        "not sprinklered"
                    };
                    for (s, e) in p.spaces.iter().zip(&eg.spaces) {
                        if s.occupancy != *occupancy || !e.analyzed || e.stair {
                            continue;
                        }
                        match e.travel_m {
                            Some(t) if t > lim => fail(&s.name, None, "exit access travel distance", t, Max, lim, Length,
                                format!("exit access travel distance {t:.2} m from the most remote point to the nearest exit > {lim:.2} m ({how})")),
                            Some(_) => {}
                            None => unmeasured.push(Advisory {
                                rule_id: r.id.clone(),
                                cite: r.cite.clone(),
                                severity: r.severity,
                                subject: s.name.clone(),
                                message: "no walking route from this room to an exit (no egress door to outside or exit stair reachable through its doors)".into(),
                                element: None,
                                check: Some("exit access travel distance".into()),
                                measured: None,
                                limit: Some(lim as f64),
                                bound: Some(Max),
                                measure: Some(Length),
                            }),
                        }
                    }
                }
                Check::CommonPath {
                    occupancy,
                    max_m,
                    max_m_sprinklered,
                    low_load_max_occupants,
                    max_m_low_load,
                } => {
                    let Some(eg) = egress else { continue };
                    let spr = p.building.sprinklered;
                    for (s, e) in p.spaces.iter().zip(&eg.spaces) {
                        if s.occupancy != *occupancy || e.stair {
                            continue;
                        }
                        let Some(cp) = e.common_path_m else { continue };
                        let load = self
                            .occupant_factor(s.occupancy)
                            .map(|f| (s.area_m2() / f).ceil() as u32);
                        let (lim, why) = match (spr, low_load_max_occupants, max_m_low_load, load) {
                            (true, ..) => (*max_m_sprinklered, "sprinklered".to_string()),
                            (false, Some(n), Some(m), Some(l)) if l <= *n => {
                                (*m, format!("occupant load {l} ≤ {n}"))
                            }
                            (false, _, _, Some(l)) => {
                                (*max_m, format!("occupant load {l}, not sprinklered"))
                            }
                            (false, ..) => (*max_m, "not sprinklered".to_string()),
                        };
                        if cp > lim {
                            fail(&s.name, None, "common path of egress travel", cp, Max, lim, Length,
                                format!("common path of egress travel {cp:.2} m before two separate routes to exits > {lim:.2} m ({why})"));
                        }
                    }
                }
                Check::ExitSeparation {
                    fraction,
                    fraction_sprinklered,
                } => {
                    let Some(eg) = egress else { continue };
                    let spr = p.building.sprinklered;
                    let f = if spr {
                        *fraction_sprinklered
                    } else {
                        *fraction
                    };
                    let how = if spr {
                        "sprinklered"
                    } else {
                        "not sprinklered"
                    };
                    let link = |id: &ElementId| eg.doors.iter().find(|d| d.id == *id);
                    let widest = |ds: &[&bim_egress::DoorLink]| {
                        let mut m = 0.0f32;
                        for (k, a) in ds.iter().enumerate() {
                            for b in &ds[k + 1..] {
                                m = m.max(bim_egress::door_separation(a, b));
                            }
                        }
                        m
                    };
                    let load = |s: &Space| {
                        self.occupant_factor(s.occupancy)
                            .map(|fa| (s.area_m2() / fa).ceil() as u32)
                    };
                    // rooms that need two ways out
                    for (s, e) in p.spaces.iter().zip(&eg.spaces) {
                        let (Some(l), Some(max1)) = (load(s), self.single_exit_limit(s.occupancy))
                        else {
                            continue;
                        };
                        let ds: Vec<_> = e.exit_access_doors.iter().filter_map(link).collect();
                        if !e.analyzed || e.stair || l <= max1 || ds.len() < 2 {
                            continue;
                        }
                        let diag = bim_egress::diagonal(&s.polygon().unwrap_or_default());
                        let (sep, need) = (widest(&ds), f * diag);
                        if sep + 1e-4 < need {
                            fail(&s.name, None, "exit separation", sep, Min, need, Length,
                                format!("exit access doors {sep:.2} m apart; {need:.2} m needed ({f:.3} of the {diag:.2} m diagonal, {how})"));
                        }
                    }
                    // stories that need two exits
                    if let Some(c) = &self.code_summary {
                        let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
                        if p.levels.is_empty() {
                            groups.push(("Building".into(), (0..p.spaces.len()).collect()));
                        }
                        for lv in &p.levels {
                            groups.push((
                                lv.name.clone(),
                                (0..p.spaces.len())
                                    .filter(|&i| p.spaces[i].level == Some(lv.id))
                                    .collect(),
                            ));
                        }
                        for (name, rooms) in groups {
                            let rooms: Vec<usize> = rooms
                                .into_iter()
                                .filter(|&i| eg.spaces[i].analyzed)
                                .collect();
                            let story_load: u32 =
                                rooms.iter().filter_map(|&i| load(&p.spaces[i])).sum();
                            let exits = eg.exits_of(&rooms);
                            if story_load <= c.single_exit_screen_load || exits.len() < 2 {
                                continue;
                            }
                            let corners: Vec<[f32; 2]> = rooms
                                .iter()
                                .flat_map(|&i| p.spaces[i].polygon().unwrap_or_default())
                                .collect();
                            let diag = bim_egress::diagonal(&corners);
                            let (sep, need) = (widest(&exits), f * diag);
                            if sep + 1e-4 < need {
                                fail(&name, None, "exit separation", sep, Min, need, Length,
                                    format!("exits from {name} {sep:.2} m apart; {need:.2} m needed ({f:.3} of the {diag:.2} m diagonal, {how})"));
                            }
                        }
                    }
                }
                Check::EscapeOpening {
                    min_area_m2,
                    min_area_grade_m2,
                    min_width_m,
                    min_height_m,
                    max_sill_m,
                } => {
                    let Some(eg) = egress else { continue };
                    let lowest = lowest_occupied_level(p);
                    for (i, s) in p.spaces.iter().enumerate() {
                        if s.room_use() != RoomUse::Sleeping
                            || !eg.spaces[i].analyzed
                            || s.occupancy == Occupancy::Unoccupied
                        {
                            continue;
                        }
                        // a door straight to outside is an escape opening
                        if eg.doors.iter().any(|d| {
                            !d.stair
                                && d.members.len() == 1
                                && matches!(d.sides, [Some(a), None] | [None, Some(a)] if a == i)
                        }) {
                            continue;
                        }
                        let min_area = if s.level.is_some() && s.level == lowest {
                            *min_area_grade_m2
                        } else {
                            *min_area_m2
                        };
                        let all: Vec<_> = eg
                            .windows
                            .iter()
                            .filter(|w| w.exterior_of() == Some(i))
                            .collect();
                        // fixed glazing cannot be opened to escape
                        let wins: Vec<_> = all
                            .iter()
                            .copied()
                            .filter(|w| w.operable != Some(false))
                            .collect();
                        let ok = |w: &&bim_egress::WindowLink| {
                            w.width * w.height >= min_area - 1e-4
                                && w.width >= *min_width_m - 1e-4
                                && w.height >= *min_height_m - 1e-4
                                && w.sill <= *max_sill_m + 1e-4
                        };
                        if wins.iter().any(ok) {
                            continue;
                        }
                        let Some(w) = wins
                            .iter()
                            .max_by(|a, b| (a.width * a.height).total_cmp(&(b.width * b.height)))
                        else {
                            unmeasured.push(Advisory {
                                rule_id: r.id.clone(),
                                cite: r.cite.clone(),
                                severity: r.severity,
                                subject: s.name.clone(),
                                message: if all.is_empty() {
                                    "sleeping room with no window or door to outside: no emergency escape and rescue opening".into()
                                } else {
                                    format!("sleeping room whose {} window(s) to outside are all fixed glazing: no emergency escape and rescue opening", all.len())
                                },
                                element: None,
                                check: Some("escape opening".into()),
                                measured: Some(0.0),
                                limit: Some(1.0),
                                bound: Some(Min),
                                measure: Some(Count),
                            });
                            continue;
                        };
                        let area = w.width * w.height;
                        let id = Some(w.id);
                        let gross = "frame opening; the net clear opening is smaller";
                        if area < min_area - 1e-4 {
                            fail(&s.name, id, "escape opening area", area, Min, min_area, Area,
                                format!("largest window to outside ({}) opens {area:.3} m2 < {min_area:.3} m2 ({gross})", w.name));
                        }
                        if w.width < *min_width_m - 1e-4 {
                            fail(&s.name, id, "escape opening width", w.width, Min, *min_width_m, Length,
                                format!("largest window to outside ({}) is {:.3} m wide < {min_width_m:.3} m ({gross})", w.name, w.width));
                        }
                        if w.height < *min_height_m - 1e-4 {
                            fail(&s.name, id, "escape opening height", w.height, Min, *min_height_m, Length,
                                format!("largest window to outside ({}) is {:.3} m high < {min_height_m:.3} m ({gross})", w.name, w.height));
                        }
                        if w.sill > *max_sill_m + 1e-4 {
                            fail(&s.name, id, "escape opening sill height", w.sill, Max, *max_sill_m, Length,
                                format!("largest window to outside ({}) has its sill {:.3} m above the floor > {max_sill_m:.3} m", w.name, w.sill));
                        }
                    }
                }
                Check::DwellingEgressDoor {
                    min_clear_width_m,
                    min_height_m,
                    leaf_to_clear_deduction_m: ded,
                } => {
                    let Some(eg) = egress else { continue };
                    // units: by name, else the whole building's rooms as one
                    let mut units: Vec<(String, Vec<usize>)> = Vec::new();
                    for (i, s) in p.spaces.iter().enumerate() {
                        if !eg.spaces[i].analyzed || s.occupancy == Occupancy::Unoccupied {
                            continue;
                        }
                        let name = s.dwelling_unit.clone().unwrap_or_else(|| p.name.clone());
                        match units.iter_mut().find(|(n, _)| *n == name) {
                            Some((_, v)) => v.push(i),
                            None => units.push((name, vec![i])),
                        }
                    }
                    for (unit, rooms) in units {
                        // doors from the unit's rooms straight to outside
                        let doors: Vec<(&Element, f32, f32)> = eg
                            .doors
                            .iter()
                            .filter(|d| !d.stair && d.members.len() == 1)
                            .filter(|d| matches!(d.sides, [Some(a), None] | [None, Some(a)] if rooms.contains(&a)))
                            .filter_map(|d| p.element(d.id).ok())
                            .filter_map(|e| match e.kind {
                                ElementKind::Door { width, height, leaves, .. } if leaves > 0 => Some((e, leaf_clear_width(width, leaves, *ded), height)),
                                _ => None,
                            })
                            .collect();
                        if doors.iter().any(|(_, c, h)| {
                            *c >= *min_clear_width_m - 1e-4 && *h >= *min_height_m - 1e-4
                        }) {
                            continue;
                        }
                        match doors.iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
                            None => unmeasured.push(Advisory {
                                rule_id: r.id.clone(),
                                cite: r.cite.clone(),
                                severity: r.severity,
                                subject: unit.clone(),
                                message: format!("{unit}: no door to outside (egress door)"),
                                element: None,
                                check: Some("egress door".into()),
                                measured: Some(0.0),
                                limit: Some(1.0),
                                bound: Some(Min),
                                measure: Some(Count),
                            }),
                            Some((e, c, h)) => {
                                if *c < *min_clear_width_m - 1e-4 {
                                    fail(&unit, Some(e.id), "egress door clear width", *c, Min, *min_clear_width_m, Length,
                                        format!("{unit}: widest door to outside ({}) gives {c:.3} m clear < {min_clear_width_m:.3} m", e.name));
                                }
                                if *h < *min_height_m - 1e-4 {
                                    fail(&unit, Some(e.id), "egress door height", *h, Min, *min_height_m, Length,
                                        format!("{unit}: widest door to outside ({}) is {h:.3} m high < {min_height_m:.3} m", e.name));
                                }
                            }
                        }
                    }
                }
                Check::NaturalLight {
                    min_glazing_fraction,
                } => {
                    let Some(eg) = egress else { continue };
                    for (i, s) in p.spaces.iter().enumerate() {
                        if !s.room_use().habitable()
                            || !eg.spaces[i].analyzed
                            || s.occupancy == Occupancy::Unoccupied
                        {
                            continue;
                        }
                        let glass: f32 = eg
                            .windows
                            .iter()
                            .filter(|w| w.exterior_of() == Some(i))
                            .map(|w| w.width * w.height)
                            .sum();
                        let frac = glass / s.area_m2().max(1e-6);
                        if frac + 1e-6 < *min_glazing_fraction {
                            fail(&s.name, None, "glazing area", frac, Min, *min_glazing_fraction, Fraction,
                                format!("windows to outside {glass:.2} m2 = {:.1}% of the {:.1} m2 floor < {:.0}% (unless artificial light is provided)", frac * 100.0, s.area_m2(), min_glazing_fraction * 100.0));
                        }
                    }
                }
                Check::HabitableRoomSize {
                    min_area_m2,
                    min_dimension_m,
                } => {
                    for s in &p.spaces {
                        let u = s.room_use();
                        if !u.habitable()
                            || u == RoomUse::Kitchen
                            || s.occupancy == Occupancy::Unoccupied
                        {
                            continue;
                        }
                        let area = s.area_m2();
                        if area < *min_area_m2 - 1e-4 {
                            fail(
                                &s.name,
                                None,
                                "habitable room area",
                                area,
                                Min,
                                *min_area_m2,
                                Area,
                                format!("habitable room {area:.2} m2 < {min_area_m2:.2} m2"),
                            );
                        }
                        if let Some(w) = s.polygon().as_deref().map(bim_core::plan::min_width) {
                            if w < *min_dimension_m - 1e-3 {
                                fail(&s.name, None, "habitable room dimension", w, Min, *min_dimension_m, Length,
                                    format!("habitable room {w:.3} m across at its narrowest < {min_dimension_m:.3} m"));
                            }
                        }
                    }
                }
                Check::CeilingHeight {
                    min_height_m,
                    min_height_bathroom_m,
                } => {
                    for s in &p.spaces {
                        let Some(h) = s.height_m else { continue };
                        let lim = match s.room_use() {
                            RoomUse::Bathroom => *min_height_bathroom_m,
                            u if u.habitable()
                                || matches!(u, RoomUse::Circulation | RoomUse::Utility) =>
                            {
                                *min_height_m
                            }
                            _ => continue,
                        };
                        if h < lim - 1e-3 {
                            fail(
                                &s.name,
                                None,
                                "ceiling height",
                                h,
                                Min,
                                lim,
                                Length,
                                format!("ceiling height {h:.3} m < {lim:.3} m"),
                            );
                        }
                    }
                }
                Check::OccupantLoadExits {
                    occupancy,
                    area_per_occupant_m2,
                    max_occupants_single_exit,
                } => {
                    for (i, s) in p
                        .spaces
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| s.occupancy == *occupancy)
                    {
                        let load = (s.area_m2() / area_per_occupant_m2).ceil() as u32;
                        let ix = ix.get_or_init(|| ProjectIndex::new(p));
                        let (exits, _) = room_exits(ix, i, egress);
                        if load > *max_occupants_single_exit && exits < 2 {
                            fail(&s.name, None, &format!("exits for an occupant load of {load}"), exits as f32, Min, 2.0, Count,
                                format!("occupant load {load} > {max_occupants_single_exit} with {exits} exit(s)"));
                        }
                    }
                }
            }
        }
        out.extend(unmeasured);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const RS: &str = include_str!("../../../rules/IN-2026.json");
    #[test]
    fn parses_shipped_rule_file() {
        assert!(RuleSet::from_json(RS).unwrap().rules.len() >= 4);
    }
    #[test]
    fn sample_project_flags_narrow_egress_door() {
        let adv = RuleSet::from_json(RS).unwrap().evaluate(&Project::sample());
        assert!(
            adv.iter()
                .any(|a| a.rule_id == "egress.door.min_clear_width"),
            "{adv:?}"
        );
    }
    #[test]
    fn clear_width_deducts_from_leaf() {
        let rs = RuleSet::from_json(RS).unwrap();
        let mut p = Project::sample();
        let set_rear = |p: &mut Project, w: f32| {
            for e in &mut p.elements {
                if let ElementKind::Door { width, .. } = &mut e.kind {
                    if e.name == "Rear exit" {
                        *width = w;
                    }
                }
            }
        };
        let flagged = |p: &Project| {
            rs.evaluate(p)
                .iter()
                .any(|a| a.subject == "Rear exit" && a.rule_id == "egress.door.min_clear_width")
        };
        // a 0.84 m leaf passes on nominal width but not after the stop/leaf deduction
        set_rear(&mut p, 0.84);
        assert!(flagged(&p));
        set_rear(&mut p, 0.9);
        assert!(!flagged(&p));
    }
    #[test]
    fn duplicate_or_non_egress_exits_do_not_count() {
        let rs = RuleSet::from_json(RS).unwrap();
        let mut p = Project::sample();
        p.spaces[0].bounds = None;
        p.spaces[0].floor_area_m2 = 1000.0; // load 72 > 49
        let flagged = |p: &Project| {
            rs.evaluate(p)
                .iter()
                .any(|a| a.rule_id.starts_with("occupant_load"))
        };
        assert!(!flagged(&p));
        let d0 = p.spaces[0].egress_doors[0];
        p.spaces[0].egress_doors = vec![d0, d0];
        assert!(flagged(&p), "same door twice is one exit");
        let d1 = p
            .elements
            .iter()
            .find(|e| e.name == "Rear exit")
            .unwrap()
            .id;
        p.spaces[0].egress_doors = vec![d0, d1];
        for e in &mut p.elements {
            if let ElementKind::Door { is_egress, .. } = &mut e.kind {
                if e.id == d1 {
                    *is_egress = false;
                }
            }
        }
        assert!(flagged(&p), "non-egress door is not an exit");
    }
    #[test]
    fn misspelt_deduction_is_rejected() {
        let bad = RS.replace("leaf_to_clear_deduction_m", "leaf_to_clear_deduction");
        assert!(RuleSet::from_json(&bad).is_err());
    }
    #[test]
    fn findings_are_structured() {
        let adv = RuleSet::from_json(RS).unwrap().evaluate(&Project::sample());
        let door = adv
            .iter()
            .find(|a| a.rule_id == "egress.door.min_clear_width")
            .unwrap();
        let main = Project::sample()
            .elements
            .iter()
            .find(|e| e.name == "Main entry")
            .unwrap()
            .id;
        assert_eq!(door.element, Some(main));
        assert_eq!(door.check.as_deref(), Some("egress door clear width"));
        assert!(
            (door.measured.unwrap() - 0.686).abs() < 1e-4
                && (door.limit.unwrap() - 0.813).abs() < 1e-4
        );
        assert_eq!(
            (door.bound, door.measure),
            (Some(Bound::Min), Some(Measure::Length))
        );
        // every rule finding fails its own bound
        for a in &adv {
            let (m, l) = (a.measured.unwrap(), a.limit.unwrap());
            match a.bound.unwrap() {
                Bound::Min => assert!(m < l, "{a:?}"),
                Bound::Max => assert!(m > l, "{a:?}"),
            }
        }
    }
    #[test]
    fn exit_table_and_plumbing_math() {
        let rs = RuleSet::from_json(RS).unwrap();
        let c = rs.code_summary.as_ref().unwrap();
        let ex: Vec<u32> = [0, 1, 500, 501, 1000, 1001]
            .iter()
            .map(|l| c.exits_required(*l))
            .collect();
        assert_eq!(ex, vec![0, 2, 2, 3, 3, 4]);
        let row = |f: &str| c.plumbing.iter().find(|r| r.fixture == f).unwrap();
        // water closets, per sex: 1 per 25 for the first 50, then 1 per 50
        assert_eq!(row("Water closets").required(7), 2); // 3.5 per sex -> 1 each
        assert_eq!(row("Water closets").required(60), 4); // 30 -> 1.2 -> 2 each
        assert_eq!(row("Water closets").required(120), 6); // 60 -> 50/25 + 10/50 = 2.2 -> 3 each
        assert_eq!(row("Water closets").per_group(120), 3);
        assert_eq!(row("Lavatories").required(200), 6); // 100 -> 80/40 + 20/80 = 2.25 -> 3 each
        assert_eq!(row("Drinking fountains").required(250), 3);
        assert_eq!(row("Service sinks").required(250), 1);
        assert_eq!(row("Service sinks").required(0), 0);
        assert_eq!(rs.occupant_factor(Occupancy::Business), Some(13.9));
        assert_eq!(rs.occupant_factor(Occupancy::Storage), None);
        assert!((rs.door_clear_deduction() - 0.064).abs() < 1e-6);
    }
    #[test]
    fn unknown_field_rejected() {
        assert!(RuleSet::from_json(r#"{"id":"x","jurisdiction":"x","code_edition":"x","verified":"x","reviewer":null,"rules":[],"bogus":1}"#).is_err());
    }
    #[test]
    fn sample_flags_stair_tread_and_nothing_on_ramp() {
        let adv = RuleSet::from_json(RS).unwrap().evaluate(&Project::sample());
        assert!(
            adv.iter()
                .any(|a| a.rule_id == "stair.geometry" && a.message.contains("tread")),
            "{adv:?}"
        );
        assert!(!adv.iter().any(|a| a.rule_id == "ramp.slope"), "{adv:?}");
        assert!(
            !adv.iter().any(|a| a.rule_id.starts_with("occupant_load")),
            "two exits present: {adv:?}"
        );
    }
    #[test]
    fn wide_leaf_and_tall_flight_flagged() {
        let rs = RuleSet::from_json(RS).unwrap();
        let mut p = Project::sample();
        let wall = p
            .elements
            .iter()
            .find(|e| e.name == "South wall")
            .unwrap()
            .id;
        p.add(Element::new(
            "wide",
            ElementKind::Door {
                host: wall,
                offset: 0.0,
                width: 1.5,
                height: 2.1,
                is_egress: false,
                leaves: 1,
            },
            Discipline::Architectural,
            PhaseId(3),
        ));
        p.add(Element::new(
            "tall flight",
            ElementKind::Stair {
                base: glam::Vec3::ZERO,
                run_length: 6.0,
                total_rise: 4.5,
                width: 1.2,
                riser_count: 25,
                along_z: false,
            },
            Discipline::Architectural,
            PhaseId(3),
        ));
        let adv = rs.evaluate(&p);
        assert!(
            adv.iter().any(|a| a.rule_id == "door.max_leaf_width"),
            "{adv:?}"
        );
        assert!(
            adv.iter().any(|a| a.rule_id == "stair.max_rise_per_flight"),
            "{adv:?}"
        );
    }
    #[test]
    fn steep_ramp_flagged() {
        let mut p = Project::new("r", "IN-2026");
        p.phases.push(Phase {
            id: PhaseId(0),
            name: "p".into(),
            duration_days: 1,
            depends_on: vec![],
        });
        p.add(Element::new(
            "steep",
            ElementKind::Ramp {
                base: glam::Vec3::ZERO,
                run_length: 1.0,
                rise: 0.2,
                width: 1.5,
            },
            Discipline::Site,
            PhaseId(0),
        ));
        let adv = RuleSet::from_json(RS).unwrap().evaluate(&p);
        assert_eq!(
            adv.iter().filter(|a| a.rule_id == "ramp.slope").count(),
            1,
            "{adv:?}"
        );
    }
    #[test]
    fn empty_project_no_advisories() {
        assert!(RuleSet::from_json(RS)
            .unwrap()
            .evaluate(&Project::new("e", "IN-2026"))
            .is_empty());
    }

    /// The sample office stretched to 70 m deep (north wall and its rear exit moved with it).
    fn deep_office() -> Project {
        let mut p = Project::sample();
        for e in &mut p.elements {
            if let ElementKind::Wall { start, end, .. } = &mut e.kind {
                if e.name == "North wall" {
                    start.z = 70.0;
                    end.z = 70.0;
                }
            }
        }
        p.spaces[0].bounds = Some([0.0, 0.0, 12.0, 70.0]);
        p
    }
    fn egress_findings(p: &Project) -> Vec<(String, Option<f64>, Option<f64>)> {
        RuleSet::from_json(RS)
            .unwrap()
            .evaluate(p)
            .into_iter()
            .filter(|a| {
                a.rule_id.starts_with("egress.travel") || a.rule_id.starts_with("egress.common")
            })
            .map(|a| (a.rule_id, a.measured, a.limit))
            .collect()
    }

    #[test]
    fn travel_distance_and_common_path() {
        // two exits at opposite ends: about 35 m to the nearer one, and two routes from the start
        assert_eq!(egress_findings(&deep_office()), vec![]);
        // only the main entry is an exit: 70 m to it, all of it common path
        let mut p = deep_office();
        for e in &mut p.elements {
            if let ElementKind::Door { is_egress, .. } = &mut e.kind {
                *is_egress = e.name == "Main entry";
            }
        }
        let f = egress_findings(&p);
        assert_eq!(f.len(), 2, "{f:?}");
        let (id, measured, limit) = &f[0];
        assert_eq!(id, "egress.travel_distance.business");
        assert!((measured.unwrap() - 70.3).abs() < 0.5, "{measured:?}");
        assert!(
            (limit.unwrap() - 60.96).abs() < 1e-3,
            "200 ft not sprinklered"
        );
        // 840 m2 / 13.9 = 61 occupants > 30: 75 ft
        assert_eq!(f[1].0, "egress.common_path.business");
        assert!((f[1].2.unwrap() - 22.86).abs() < 1e-3);
        // sprinklered: travel passes (300 ft), common path still fails (100 ft)
        p.building.sprinklered = true;
        let f = egress_findings(&p);
        assert_eq!(f.len(), 1, "{f:?}");
        assert!((f[0].2.unwrap() - 30.48).abs() < 1e-3);
        // no egress door at all: flagged as no route, nothing measured
        for e in &mut p.elements {
            if let ElementKind::Door { is_egress, .. } = &mut e.kind {
                *is_egress = false;
            }
        }
        let f = egress_findings(&p);
        assert_eq!(
            f,
            vec![(
                "egress.travel_distance.business".to_string(),
                None,
                Some(91.44f32 as f64)
            )]
        );
        // a space with only an area is not checked
        p.spaces[0].bounds = None;
        assert_eq!(egress_findings(&p), vec![]);
    }

    #[test]
    fn exit_separation() {
        let only = |p: &Project| {
            RuleSet::from_json(RS)
                .unwrap()
                .evaluate(p)
                .into_iter()
                .filter(|a| a.rule_id == "egress.exit_separation")
                .map(|a| (a.subject, a.measured.unwrap(), a.limit.unwrap()))
                .collect::<Vec<_>>()
        };
        // the sample: 7 occupants, one exit would do, nothing to check
        assert_eq!(only(&Project::sample()), vec![]);
        // 70 m deep, 61 occupants: two exits at opposite ends, far apart
        let mut p = deep_office();
        assert_eq!(only(&p), vec![]);
        // the second exit moved next to the main entry (south wall, 7.0..7.9 m)
        let south = p
            .elements
            .iter()
            .find(|e| e.name == "South wall")
            .unwrap()
            .id;
        for e in &mut p.elements {
            if let ElementKind::Door { host, offset, .. } = &mut e.kind {
                if e.name == "Rear exit" {
                    *host = south;
                    *offset = 7.0;
                }
            }
        }
        let f = only(&p);
        // centres 5.375 and 7.45 m, less half of 0.75 and 0.9: 1.25 m apart; the room's and
        // the story's diagonal is sqrt(12^2 + 70^2) = 71.02 m, half of it 35.51 m
        assert_eq!(f.len(), 2, "{f:?}");
        assert_eq!(f[0].0, "Open office");
        assert_eq!(f[1].0, "Level 1");
        for (_, sep, need) in &f {
            assert!(
                (sep - 1.25).abs() < 1e-3 && (need - 35.51).abs() < 0.01,
                "{sep} {need}"
            );
        }
        // sprinklered: a third of the diagonal
        p.building.sprinklered = true;
        assert!((only(&p)[0].2 - 0.333 * 71.02).abs() < 0.01);
    }

    #[test]
    fn door_leaves_and_stair_width_for_small_loads() {
        let rs = RuleSet::from_json(RS).unwrap();
        let mut p = Project::sample();
        let ids = |p: &Project, rule: &str| {
            rs.evaluate(p)
                .into_iter()
                .filter(|a| a.rule_id == rule)
                .map(|a| a.subject)
                .collect::<Vec<_>>()
        };
        // a 1.8 m pair: each leaf 0.9 m, within 48 in; one leaf less its stop gives 0.836 m clear
        for e in &mut p.elements {
            if let ElementKind::Door { width, leaves, .. } = &mut e.kind {
                if e.name == "Main entry" {
                    *width = 1.8;
                    *leaves = 2;
                }
            }
        }
        assert!(ids(&p, "door.max_leaf_width").is_empty());
        assert!(!ids(&p, "egress.door.min_clear_width").contains(&"Main entry".to_string()));
        // as one leaf it is too wide
        for e in &mut p.elements {
            if let ElementKind::Door { leaves, .. } = &mut e.kind {
                if e.name == "Main entry" {
                    *leaves = 1;
                }
            }
        }
        assert_eq!(ids(&p, "door.max_leaf_width"), vec!["Main entry"]);
        // a cased opening: no leaf to check, its full width is clear
        for e in &mut p.elements {
            if let ElementKind::Door { leaves, width, .. } = &mut e.kind {
                if e.name == "Main entry" {
                    *leaves = 0;
                    *width = 0.82;
                }
            }
        }
        assert!(ids(&p, "door.max_leaf_width").is_empty());
        assert!(!ids(&p, "egress.door.min_clear_width").contains(&"Main entry".to_string()));
        // the sample stair narrowed to 1.0 m (to a mezzanine with no level of its own) needs 44 in;
        // with a level at its head holding 7 occupants, 36 in is enough
        let stair = |p: &Project| {
            rs.evaluate(p)
                .into_iter()
                .filter(|a| {
                    a.rule_id == "stair.geometry" && a.check.as_deref() == Some("stair width")
                })
                .count()
        };
        let mut q = Project::sample();
        for e in &mut q.elements {
            if let ElementKind::Stair { width, .. } = &mut e.kind {
                *width = 1.0;
            }
        }
        let (top, w) = q
            .elements
            .iter()
            .find_map(|e| match e.kind {
                ElementKind::Stair {
                    base,
                    total_rise,
                    width,
                    ..
                } => Some((base.y + total_rise, width)),
                _ => None,
            })
            .unwrap();
        assert!((0.914..1.118).contains(&w), "{w}");
        assert_eq!(stair(&q), 1);
        q.levels.push(Level {
            id: LevelId(9),
            name: "Mezzanine".into(),
            elevation_m: top,
        });
        q.spaces[0].level = Some(LevelId(9));
        assert_eq!(stair(&q), 0);
    }

    #[test]
    fn dwelling_unit_exceptions() {
        let rs = RuleSet::from_json(RS).unwrap();
        let mut p = Project::sample();
        // the office becomes an apartment with a bedroom (x 0..4, z 5..8) behind a 2.0 m door
        let w = p.add(Element::new(
            "Bedroom wall",
            ElementKind::Wall {
                start: glam::vec3(0.0, 0.2, 5.0),
                end: glam::vec3(4.0, 0.2, 5.0),
                height: 2.8,
                thickness: 0.1,
            },
            Discipline::Architectural,
            PhaseId(2),
        ));
        p.add(Element::new(
            "Bedroom door",
            ElementKind::Door {
                host: w,
                offset: 1.0,
                width: 0.8,
                height: 2.0,
                is_egress: true,
                leaves: 1,
            },
            Discipline::Architectural,
            PhaseId(3),
        ));
        let mut bed = Space::new("Bedroom", Occupancy::Residential, 0.0);
        bed.outline = Some(vec![[0.0, 5.0], [4.0, 5.0], [4.0, 8.0], [0.0, 8.0]]);
        bed.level = Some(LevelId(0));
        p.spaces.push(bed);
        p.spaces[0].occupancy = Occupancy::Residential;
        let found = |p: &Project| {
            rs.evaluate(p)
                .into_iter()
                .filter(|a| a.subject == "Bedroom door")
                .map(|a| a.rule_id)
                .collect::<Vec<_>>()
        };
        // no unit: 80 in height and 32 in clear width apply
        assert_eq!(
            found(&p),
            vec!["egress.door.min_clear_width", "door.min_height"]
        );
        // one unit: 78 in, and the interior door needs no 32 in clear width
        for s in &mut p.spaces {
            s.dwelling_unit = Some("Apt 1".into());
        }
        assert_eq!(found(&p), Vec::<String>::new());
        // a 1.95 m door is still too low
        for e in &mut p.elements {
            if let ElementKind::Door { height, .. } = &mut e.kind {
                if e.name == "Bedroom door" {
                    *height = 1.95;
                }
            }
        }
        let msg: Vec<_> = rs
            .evaluate(&p)
            .into_iter()
            .filter(|a| a.subject == "Bedroom door")
            .map(|a| a.message)
            .collect();
        assert_eq!(
            msg,
            vec!["door height 1.950 m < 1.981 m (within dwelling unit Apt 1)"]
        );
    }

    const IRC: &str = include_str!("../../../rules/IRC-2021.json");

    /// A 3 x 3 m bedroom (walls around it, a 0.8 m door to outside on the south wall) with
    /// one window on the north wall.
    fn small_house(win: (f32, f32, f32)) -> Project {
        let mut p = Project::new("House", "IRC-2021");
        p.phases.push(Phase {
            id: PhaseId(0),
            name: "p".into(),
            duration_days: 1,
            depends_on: vec![],
        });
        let wall = |p: &mut Project, a: [f32; 2], b: [f32; 2]| {
            p.add(Element::new(
                "wall",
                ElementKind::Wall {
                    start: glam::vec3(a[0], 0.0, a[1]),
                    end: glam::vec3(b[0], 0.0, b[1]),
                    height: 2.7,
                    thickness: 0.2,
                },
                Discipline::Architectural,
                PhaseId(0),
            ))
        };
        let south = wall(&mut p, [0.0, 0.0], [3.0, 0.0]);
        wall(&mut p, [3.0, 0.0], [3.0, 3.0]);
        let north = wall(&mut p, [3.0, 3.0], [0.0, 3.0]);
        wall(&mut p, [0.0, 3.0], [0.0, 0.0]);
        p.add(Element::new(
            "Window",
            ElementKind::Window {
                host: north,
                offset: 1.0,
                width: win.0,
                height: win.1,
                sill: win.2,
                operable: None,
            },
            Discipline::Architectural,
            PhaseId(0),
        ));
        let mut s = Space::new("Bedroom", Occupancy::Residential, 0.0);
        s.outline = Some(vec![[0.0, 0.0], [3.0, 0.0], [3.0, 3.0], [0.0, 3.0]]);
        p.spaces.push(s);
        // the house's only door to outside, in the bedroom's south wall (a door straight to
        // outside would itself be an escape opening, so the bedroom tests remove it)
        p.add(Element::new(
            "Front door",
            ElementKind::Door {
                host: south,
                offset: 1.0,
                width: 0.8,
                height: 2.0,
                is_egress: true,
                leaves: 1,
            },
            Discipline::Architectural,
            PhaseId(0),
        ));
        p
    }
    fn irc(p: &Project) -> Vec<(String, String)> {
        RuleSet::from_json(IRC)
            .unwrap()
            .evaluate(p)
            .into_iter()
            .map(|a| (a.rule_id, a.check.unwrap_or_default()))
            .collect()
    }
    fn without_door(mut p: Project) -> Project {
        p.elements.retain(|e| e.name != "Front door");
        p
    }

    #[test]
    fn irc_escape_opening_light_and_egress_door() {
        // 0.6 x 0.6 m window: too small an opening, too narrow, too low; 4% glazing
        let f = irc(&without_door(small_house((0.6, 0.6, 0.9))));
        for c in ["escape opening area", "escape opening height"] {
            assert!(
                f.contains(&("irc.escape_opening".into(), c.into())),
                "{c}: {f:?}"
            );
        }
        assert!(
            !f.iter().any(|(_, c)| c == "escape opening width"),
            "0.6 m wide is enough: {f:?}"
        );
        assert!(f.contains(&("irc.natural_light".into(), "glazing area".into())));
        // no door to outside at all
        assert!(f.contains(&("irc.egress_door".into(), "egress door".into())));
        // a 1.0 x 1.0 m window with a 0.6 m sill passes, and gives 11% glazing
        let f = irc(&without_door(small_house((1.0, 1.0, 0.6))));
        assert!(
            !f.iter()
                .any(|(r, _)| r == "irc.escape_opening" || r == "irc.natural_light"),
            "{f:?}"
        );
        // ... unless it is fixed glazing
        let mut p = without_door(small_house((1.0, 1.0, 0.6)));
        for e in &mut p.elements {
            if let ElementKind::Window { operable, .. } = &mut e.kind {
                *operable = Some(false);
            }
        }
        assert!(irc(&p).contains(&("irc.escape_opening".into(), "escape opening".into())));
        // sill 1.2 m above the floor: too high
        let f = irc(&without_door(small_house((1.0, 1.0, 1.2))));
        assert!(f.contains(&(
            "irc.escape_opening".into(),
            "escape opening sill height".into()
        )));
        // the 0.8 m front door: 0.736 m clear < 32 in; 2.0 m high, enough for 78 in
        let f = irc(&small_house((1.0, 1.0, 0.6)));
        assert!(
            f.contains(&("irc.egress_door".into(), "egress door clear width".into())),
            "{f:?}"
        );
        assert!(!f.iter().any(|(_, c)| c == "egress door height"));
    }

    #[test]
    fn irc_room_size_and_ceiling_height() {
        let mut p = small_house((1.0, 1.0, 0.6));
        p.spaces[0].outline = Some(vec![[0.0, 0.0], [3.0, 0.0], [3.0, 2.0], [0.0, 2.0]]);
        p.spaces[0].height_m = Some(2.0);
        let f = irc(&p);
        for c in [
            "habitable room area",
            "habitable room dimension",
            "ceiling height",
        ] {
            assert!(
                f.contains(&("irc.room_size".into(), c.into()))
                    || f.contains(&("irc.ceiling_height".into(), c.into())),
                "{c}: {f:?}"
            );
        }
        // a 2.0 m bathroom ceiling is too low too (6 ft 8 in = 2.032 m), a closet is not checked
        p.spaces[0].name = "Bathroom".into();
        assert!(irc(&p).contains(&("irc.ceiling_height".into(), "ceiling height".into())));
        p.spaces[0].use_ = Some(RoomUse::Storage);
        let f = irc(&p);
        assert!(
            !f.iter()
                .any(|(r, _)| r == "irc.ceiling_height" || r == "irc.room_size"),
            "{f:?}"
        );
    }
}
