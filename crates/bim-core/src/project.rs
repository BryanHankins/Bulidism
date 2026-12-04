use crate::index::{Lookup, ProjectIndex};
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    #[error("unsupported schema version {0}, expected {SCHEMA_VERSION}")]
    Schema(u32),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("element {0:?} not found")]
    MissingElement(ElementId),
    #[error("{0}")]
    Invalid(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Phase {
    pub id: PhaseId,
    pub name: String,
    pub duration_days: u32,
    pub depends_on: Vec<PhaseId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub schema_version: u32,
    pub name: String,
    /// Jurisdiction rule set id, e.g. "IN-2026" or "IBC-2024".
    pub rule_set: String,
    pub phases: Vec<Phase>,
    /// Storeys, any order; elements and spaces refer to them by id. Optional in JSON.
    #[serde(default)]
    pub levels: Vec<Level>,
    #[serde(default)]
    pub building: BuildingInfo,
    pub elements: Vec<Element>,
    pub spaces: Vec<Space>,
    /// For imported models: the translation (metres, model axes) added to source coordinates
    /// when the model was re-centred, so exports (BCF viewpoints) can map back to the source.
    #[serde(default)]
    pub source_offset: Option<[f32; 3]>,
    /// Unit cost in cents per quantity unit, keyed by cost code.
    pub unit_costs: HashMap<String, Cents>,
}

impl Project {
    pub fn new(name: impl Into<String>, rule_set: impl Into<String>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            name: name.into(),
            rule_set: rule_set.into(),
            phases: vec![],
            levels: vec![],
            building: BuildingInfo::default(),
            elements: vec![],
            spaces: vec![],
            source_offset: None,
            unit_costs: HashMap::new(),
        }
    }
    pub fn to_json(&self) -> Result<String, ProjectError> {
        Ok(serde_json::to_string_pretty(self)?)
    }
    pub fn from_json(s: &str) -> Result<Self, ProjectError> {
        let p: Project = serde_json::from_str(s)?;
        if p.schema_version != SCHEMA_VERSION {
            return Err(ProjectError::Schema(p.schema_version));
        }
        Ok(p)
    }
    pub fn element(&self, id: ElementId) -> Result<&Element, ProjectError> {
        self.elements
            .iter()
            .find(|e| e.id == id)
            .ok_or(ProjectError::MissingElement(id))
    }
    pub fn add(&mut self, e: Element) -> ElementId {
        let id = e.id;
        self.elements.push(e);
        id
    }

    pub fn phase(&self, id: PhaseId) -> Option<&Phase> {
        self.phases.iter().find(|p| p.id == id)
    }

    pub fn level(&self, id: LevelId) -> Option<&Level> {
        self.levels.iter().find(|l| l.id == id)
    }

    /// Doors and windows hosted by `wall`, as (offset, width, height, sill) sorted by offset.
    pub fn openings_in(&self, wall: ElementId) -> Vec<crate::Opening> {
        let mut v: Vec<crate::Opening> = self
            .elements
            .iter()
            .filter_map(|e| e.kind.opening().filter(|(h, _)| *h == wall).map(|(_, o)| o))
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v
    }

    /// Structural integrity checks a UI must run before rendering or scheduling.
    pub fn validate(&self) -> Vec<ProjectError> {
        let ix = ProjectIndex::new(self);
        let mut errs = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for ph in &self.phases {
            if !seen.insert(ph.id) {
                errs.push(ProjectError::Invalid(format!(
                    "duplicate phase {:?}",
                    ph.id
                )));
            }
        }
        let mut codes: Vec<_> = self.unit_costs.iter().filter(|(_, c)| c.0 < 0).collect();
        codes.sort();
        for (code, _) in codes {
            errs.push(ProjectError::Invalid(format!(
                "unit cost for '{code}' is negative"
            )));
        }
        let mut lvls = std::collections::HashSet::new();
        for l in &self.levels {
            if !lvls.insert(l.id) {
                errs.push(ProjectError::Invalid(format!("duplicate level {:?}", l.id)));
            }
        }
        let unknown_level = |lv: Option<LevelId>| lv.is_some_and(|l| !lvls.contains(&l));
        for e in self.elements.iter().filter(|e| unknown_level(e.level)) {
            errs.push(ProjectError::Invalid(format!(
                "element '{}' is on unknown level {:?}",
                e.name, e.level
            )));
        }
        for s in self.spaces.iter().filter(|s| unknown_level(s.level)) {
            errs.push(ProjectError::Invalid(format!(
                "space '{}' is on unknown level {:?}",
                s.name, s.level
            )));
        }
        for s in &self.spaces {
            if let Some(why) = s.outline.as_deref().and_then(crate::plan::outline_problem) {
                errs.push(ProjectError::Invalid(format!(
                    "space '{}' outline {why}",
                    s.name
                )));
            }
        }
        let mut ids = std::collections::HashSet::new();
        for e in &self.elements {
            if !ids.insert(e.id) {
                errs.push(ProjectError::Invalid(format!(
                    "element '{}' reuses id {}",
                    e.name, e.id.0
                )));
            }
        }
        for e in &self.elements {
            if self.phase(e.phase).is_none() {
                errs.push(ProjectError::Invalid(format!(
                    "element '{}' references unknown phase {:?}",
                    e.name, e.phase
                )));
            }
            let bad_dim = match &e.kind {
                ElementKind::Wall {
                    height,
                    thickness,
                    start,
                    end,
                } => *height <= 0.0 || *thickness <= 0.0 || start.distance(*end) <= 0.0,
                ElementKind::Slab {
                    size_x,
                    size_z,
                    thickness,
                    ..
                } => *size_x <= 0.0 || *size_z <= 0.0 || *thickness <= 0.0,
                ElementKind::Column {
                    width,
                    depth,
                    height,
                    ..
                } => *width <= 0.0 || *depth <= 0.0 || *height <= 0.0,
                ElementKind::Beam {
                    width,
                    depth,
                    start,
                    end,
                } => *width <= 0.0 || *depth <= 0.0 || start.distance(*end) <= 0.0,
                ElementKind::Door { width, height, .. } => *width <= 0.0 || *height <= 0.0,
                ElementKind::Window {
                    width,
                    height,
                    sill,
                    ..
                } => *width <= 0.0 || *height <= 0.0 || *sill < 0.0,
                ElementKind::Stair {
                    run_length,
                    total_rise,
                    width,
                    riser_count,
                    ..
                } => *run_length <= 0.0 || *total_rise <= 0.0 || *width <= 0.0 || *riser_count == 0,
                ElementKind::Ramp {
                    run_length,
                    rise,
                    width,
                    ..
                } => *run_length <= 0.0 || *rise < 0.0 || *width <= 0.0,
                ElementKind::Mesh { asset, .. } => asset.is_empty(),
            };
            if bad_dim {
                errs.push(ProjectError::Invalid(format!(
                    "element '{}' has non-positive dimensions",
                    e.name
                )));
            }
            if let Some((host, (offset, width, height, sill))) = e.kind.opening() {
                let what = if matches!(e.kind, ElementKind::Window { .. }) {
                    "window"
                } else {
                    "door"
                };
                let (offset, width) = (&offset, &width);
                let height = sill + height;
                match ix.get(host) {
                    Ok(Element {
                        kind:
                            ElementKind::Wall {
                                start,
                                end,
                                height: wh,
                                ..
                            },
                        ..
                    }) => {
                        if *offset < 0.0 {
                            errs.push(ProjectError::Invalid(format!(
                                "{what} '{}' has a negative offset",
                                e.name
                            )));
                        }
                        if offset + width > start.distance(*end) + 1e-4 {
                            errs.push(ProjectError::Invalid(format!(
                                "{what} '{}' extends past its host wall",
                                e.name
                            )));
                        }
                        if height > *wh + 1e-4 {
                            errs.push(ProjectError::Invalid(format!(
                                "{what} '{}' taller than its host wall",
                                e.name
                            )));
                        }
                    }
                    Ok(_) => errs.push(ProjectError::Invalid(format!(
                        "{what} '{}' host is not a wall",
                        e.name
                    ))),
                    Err(err) => errs.push(err),
                }
            }
        }
        for w in &self.elements {
            if let ElementKind::Wall { .. } = w.kind {
                let ops = ix.openings(w.id);
                // openings may sit above one another (a window over a door), not side by side
                // at the same height
                let clash = |a: &crate::Opening, b: &crate::Opening| {
                    b.0 < a.0 + a.1 - 1e-4
                        && a.0 < b.0 + b.1 - 1e-4
                        && b.3 < a.3 + a.2 - 1e-4
                        && a.3 < b.3 + b.2 - 1e-4
                };
                if (0..ops.len()).any(|i| (i + 1..ops.len()).any(|j| clash(&ops[i], &ops[j]))) {
                    errs.push(ProjectError::Invalid(format!(
                        "wall '{}' has overlapping openings",
                        w.name
                    )));
                }
            }
        }
        self.validate_element_deps(&ix, &mut errs);
        for s in &self.spaces {
            if s.area_m2() <= 0.0 {
                errs.push(ProjectError::Invalid(format!(
                    "space '{}' has non-positive floor area",
                    s.name
                )));
            }
            for d in &s.egress_doors {
                match ix.get(*d).ok() {
                    None => errs.push(ProjectError::Invalid(format!(
                        "space '{}' references unknown egress door",
                        s.name
                    ))),
                    Some(e) if !matches!(e.kind, ElementKind::Door { .. }) => {
                        errs.push(ProjectError::Invalid(format!(
                            "space '{}' egress reference '{}' is not a door",
                            s.name, e.name
                        )))
                    }
                    Some(_) => {}
                }
            }
        }
        errs
    }

    /// Element `depends_on`: known ids, no self-reference, no cycles (Kahn; duplicate ids
    /// resolve to the first element, as `element()` does).
    fn validate_element_deps(&self, ix: &ProjectIndex, errs: &mut Vec<ProjectError>) {
        let n = self.elements.len();
        let mut indeg = vec![0usize; n];
        let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (i, e) in self.elements.iter().enumerate() {
            let mut seen = std::collections::HashSet::new();
            for d in &e.depends_on {
                if *d == e.id {
                    errs.push(ProjectError::Invalid(format!(
                        "element '{}' depends on itself",
                        e.name
                    )));
                } else if let Some(j) = ix.position(*d) {
                    if seen.insert(j) {
                        indeg[i] += 1;
                        succ[j].push(i);
                    }
                } else {
                    errs.push(ProjectError::Invalid(format!(
                        "element '{}' depends on unknown element {}",
                        e.name, d.0
                    )));
                }
            }
        }
        let mut ready: Vec<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
        let mut done = 0;
        while let Some(i) = ready.pop() {
            done += 1;
            for &s in &succ[i] {
                indeg[s] -= 1;
                if indeg[s] == 0 {
                    ready.push(s);
                }
            }
        }
        if done < n {
            let stuck: Vec<&str> = (0..n)
                .filter(|&i| indeg[i] > 0)
                .map(|i| self.elements[i].name.as_str())
                .collect();
            errs.push(ProjectError::Invalid(format!(
                "element dependency cycle (blocking {} element(s)), including '{}'",
                stuck.len(),
                stuck[0]
            )));
        }
    }

    /// Small demo used by the viewer and tests. Entry door is deliberately
    /// narrower than the egress minimum so the rule engine has something to flag.
    /// Element ids are fixed so exported assets and golden files stay stable.
    pub fn sample() -> Self {
        use glam::vec3;
        let mut p = Project::new("Sample Office", "IN-2026");
        p.phases = vec![
            Phase {
                id: PhaseId(0),
                name: "Foundation".into(),
                duration_days: 10,
                depends_on: vec![],
            },
            Phase {
                id: PhaseId(1),
                name: "Structure".into(),
                duration_days: 15,
                depends_on: vec![PhaseId(0)],
            },
            Phase {
                id: PhaseId(2),
                name: "Envelope".into(),
                duration_days: 12,
                depends_on: vec![PhaseId(1)],
            },
            Phase {
                id: PhaseId(3),
                name: "Fit-out".into(),
                duration_days: 20,
                depends_on: vec![PhaseId(2)],
            },
        ];
        p.unit_costs.insert("A1010".into(), Cents(18_000)); // slab per m3
        p.unit_costs.insert("B1010".into(), Cents(95_000)); // columns per m3
        p.unit_costs.insert("B2010".into(), Cents(22_000)); // ext walls per m2
        p.unit_costs.insert("C1020".into(), Cents(85_000)); // doors each
        let mut e = Element::new(
            "Ground slab",
            ElementKind::Slab {
                origin: vec3(0.0, 0.0, 0.0),
                size_x: 12.0,
                size_z: 8.0,
                thickness: 0.2,
            },
            Discipline::Structural,
            PhaseId(0),
        );
        e.cost_code = "A1010".into();
        p.add(e);
        for (i, (x, z)) in [(0.0, 0.0), (12.0, 0.0), (0.0, 8.0), (12.0, 8.0)]
            .iter()
            .enumerate()
        {
            let mut c = Element::new(
                format!("Column {}", i + 1),
                ElementKind::Column {
                    base: vec3(*x, 0.2, *z),
                    width: 0.4,
                    depth: 0.4,
                    height: 3.2,
                },
                Discipline::Structural,
                PhaseId(1),
            );
            c.cost_code = "B1010".into();
            p.add(c);
        }
        let mut w = Element::new(
            "South wall",
            ElementKind::Wall {
                start: vec3(0.0, 0.2, 0.0),
                end: vec3(12.0, 0.2, 0.0),
                height: 3.0,
                thickness: 0.25,
            },
            Discipline::Architectural,
            PhaseId(2),
        );
        w.cost_code = "B2010".into();
        let wall_id = p.add(w);
        let mut d = Element::new(
            "Main entry",
            ElementKind::Door {
                host: wall_id,
                offset: 5.0,
                width: 0.75,
                height: 2.1,
                is_egress: true,
                leaves: 1,
                swing: Some(DoorSwing {
                    hinge: OpeningEnd::Start,
                    toward: WallFace::Left,
                }),
            },
            Discipline::Architectural,
            PhaseId(3),
        );
        d.cost_code = "C1020".into();
        let door_id = p.add(d);
        let mut w2 = Element::new(
            "North wall",
            ElementKind::Wall {
                start: vec3(0.0, 0.2, 8.0),
                end: vec3(12.0, 0.2, 8.0),
                height: 3.0,
                thickness: 0.25,
            },
            Discipline::Architectural,
            PhaseId(2),
        );
        w2.cost_code = "B2010".into();
        w2.start_offset_days = 4;
        let w2_id = p.add(w2);
        let mut d2 = Element::new(
            "Rear exit",
            ElementKind::Door {
                host: w2_id,
                offset: 9.0,
                width: 0.9,
                height: 2.1,
                is_egress: true,
                leaves: 1,
                swing: Some(DoorSwing {
                    hinge: OpeningEnd::Start,
                    toward: WallFace::Right,
                }),
            },
            Discipline::Architectural,
            PhaseId(3),
        );
        d2.cost_code = "C1020".into();
        let door2_id = p.add(d2);
        let mut b = Element::new(
            "Roof beam",
            ElementKind::Beam {
                start: vec3(0.0, 3.4, 0.0),
                end: vec3(12.0, 3.4, 8.0),
                width: 0.3,
                depth: 0.5,
            },
            Discipline::Structural,
            PhaseId(1),
        );
        b.cost_code = "B1010".into();
        b.start_offset_days = 8;
        p.add(b);
        let mut st = Element::new(
            "Stair to mezzanine",
            ElementKind::Stair {
                base: vec3(1.0, 0.2, 3.0),
                run_length: 3.5,
                total_rise: 3.0,
                width: 1.2,
                riser_count: 17,
                along_z: false,
            },
            Discipline::Architectural,
            PhaseId(3),
        );
        st.cost_code = "C2010".into();
        p.add(st);
        let mut r = Element::new(
            "Entry ramp",
            ElementKind::Ramp {
                base: vec3(6.0, 0.0, -3.0),
                run_length: 2.4,
                rise: 0.2,
                width: 1.2,
            },
            Discipline::Site,
            PhaseId(3),
        );
        r.cost_code = "G2030".into();
        p.add(r);
        p.unit_costs.insert("C2010".into(), Cents(120_000)); // stairs per m run
        p.unit_costs.insert("G2030".into(), Cents(35_000)); // ramp per m2
        p.spaces.push(Space {
            name: "Open office".into(),
            occupancy: Occupancy::Business,
            floor_area_m2: 96.0,
            egress_doors: vec![door_id, door2_id],
            bounds: Some([0.0, 0.0, 12.0, 8.0]),
            level: Some(LevelId(0)),
            outline: None,
            dwelling_unit: None,
            use_: None,
            height_m: None,
        });
        // one storey at the top of the ground slab; the entry ramp is site work
        p.levels = vec![Level {
            id: LevelId(0),
            name: "Level 1".into(),
            elevation_m: 0.2,
        }];
        for e in &mut p.elements {
            if !matches!(e.kind, ElementKind::Ramp { .. }) {
                e.level = Some(LevelId(0));
            }
        }
        p.assign_fixed_ids(0x5a3b_0000_0000_4000_8000_0000_0000_0000);
        p
    }

    /// Replace every element id with a deterministic one derived from `seed` + index,
    /// rewriting door hosts and space egress references. Used for stable fixtures.
    pub fn assign_fixed_ids(&mut self, seed: u128) {
        let map: HashMap<ElementId, ElementId> = self
            .elements
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id, ElementId(uuid::Uuid::from_u128(seed + i as u128 + 1))))
            .collect();
        for e in &mut self.elements {
            e.id = map[&e.id];
            if let ElementKind::Door { host, .. } = &mut e.kind {
                if let Some(n) = map.get(host) {
                    *host = *n;
                }
            }
            for d in &mut e.depends_on {
                if let Some(n) = map.get(d) {
                    *d = *n;
                }
            }
        }
        for s in &mut self.spaces {
            for d in &mut s.egress_doors {
                if let Some(n) = map.get(d) {
                    *d = *n;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn json_round_trip() {
        let p = Project::sample();
        let s = p.to_json().unwrap();
        assert_eq!(Project::from_json(&s).unwrap(), p);
    }
    #[test]
    fn rejects_bad_schema() {
        let s = r#"{"schema_version":99,"name":"x","rule_set":"x","phases":[],"elements":[],"spaces":[],"unit_costs":{}}"#;
        assert!(matches!(
            Project::from_json(s),
            Err(ProjectError::Schema(99))
        ));
    }
    #[test]
    fn missing_element() {
        assert!(Project::sample().element(ElementId::new()).is_err());
    }
    #[test]
    fn sample_validates() {
        let e = Project::sample().validate();
        assert!(e.is_empty(), "{e:?}");
    }
    #[test]
    fn validate_catches_bad_door() {
        let mut p = Project::sample();
        let wall = p
            .elements
            .iter()
            .find(|e| e.name == "South wall")
            .unwrap()
            .id;
        p.add(Element::new(
            "bad",
            ElementKind::Door {
                host: wall,
                offset: 11.8,
                width: 1.0,
                height: 2.0,
                is_egress: false,
                leaves: 1,
                swing: None,
            },
            Discipline::Architectural,
            PhaseId(9),
        ));
        let errs = p.validate();
        assert_eq!(errs.len(), 2, "{errs:?}");
    }
    #[test]
    fn validate_rejects_overlapping_and_negative_doors() {
        let mut p = Project::sample();
        let wall = p
            .elements
            .iter()
            .find(|e| e.name == "South wall")
            .unwrap()
            .id;
        for (name, offset) in [("overlap", 5.2), ("negative", -0.5)] {
            p.add(Element::new(
                name,
                ElementKind::Door {
                    host: wall,
                    offset,
                    width: 0.9,
                    height: 2.1,
                    is_egress: false,
                    leaves: 1,
                    swing: None,
                },
                Discipline::Architectural,
                PhaseId(3),
            ));
        }
        let errs: Vec<String> = p.validate().iter().map(|e| e.to_string()).collect();
        assert_eq!(errs.len(), 2, "{errs:?}");
        assert!(errs.iter().any(|e| e.contains("negative offset")));
        assert!(errs.iter().any(|e| e.contains("overlapping")));
    }
    #[test]
    fn validate_rejects_negative_unit_cost() {
        let mut p = Project::sample();
        p.unit_costs.insert("B2010".into(), Cents(-1));
        let errs = p.validate();
        assert_eq!(errs.len(), 1, "{errs:?}");
    }
    #[test]
    fn validate_rejects_duplicate_element_id() {
        let mut p = Project::sample();
        let mut dup = p.elements[0].clone();
        dup.name = "copy".into();
        p.add(dup);
        let errs = p.validate();
        assert_eq!(errs.len(), 1, "{errs:?}");
    }
    #[test]
    fn levels_are_optional_and_validated() {
        // projects saved before levels existed still load
        let mut v: serde_json::Value =
            serde_json::from_str(&Project::sample().to_json().unwrap()).unwrap();
        v.as_object_mut().unwrap().remove("levels");
        for e in v["elements"].as_array_mut().unwrap() {
            e.as_object_mut().unwrap().remove("level");
        }
        v["spaces"][0].as_object_mut().unwrap().remove("level");
        let old = Project::from_json(&v.to_string()).unwrap();
        assert!(old.levels.is_empty() && old.elements.iter().all(|e| e.level.is_none()));
        assert!(old.validate().is_empty());

        let mut p = Project::sample();
        assert_eq!(p.level(LevelId(0)).unwrap().name, "Level 1");
        p.elements[0].level = Some(LevelId(7));
        p.spaces[0].level = Some(LevelId(7));
        p.levels.push(p.levels[0].clone());
        let errs = p.validate();
        assert_eq!(errs.len(), 3, "{errs:?}");
    }
    #[test]
    fn space_outline_drives_area_and_must_be_simple() {
        let mut p = Project::sample();
        p.spaces[0].outline = Some(vec![
            [0.0, 0.0],
            [12.0, 0.0],
            [12.0, 4.0],
            [6.0, 4.0],
            [6.0, 8.0],
            [0.0, 8.0],
        ]);
        assert!((p.spaces[0].area_m2() - 72.0).abs() < 1e-4);
        assert_eq!(p.spaces[0].polygon().unwrap().len(), 6);
        assert!(p.validate().is_empty());
        p.spaces[0].outline = Some(vec![[0.0, 0.0], [2.0, 2.0], [2.0, 0.0], [0.0, 2.0]]);
        let errs = p.validate();
        assert!(
            errs.iter().any(|e| e.to_string().contains("outline edges")),
            "{errs:?}"
        );
        // round-trips, and older files without it still load
        p.spaces[0].outline = None;
        assert!(!p.to_json().unwrap().contains("outline"));
    }

    #[test]
    fn room_use_from_names() {
        use RoomUse::*;
        for (n, u) in [
            ("Bedroom 2", Sleeping),
            ("Master Bed", Sleeping),
            ("Kitchen", Kitchen),
            ("Living Room", Living),
            ("Family", Living),
            ("Bathroom 1", Bathroom),
            ("WC", Bathroom),
            ("Hallway", Circulation),
            ("Foyer", Circulation),
            ("Stair", Circulation),
            ("Closet", Storage),
            ("Utility", Utility),
            ("Garage", Garage),
            ("Room", Other),
        ] {
            assert_eq!(RoomUse::from_name(n), u, "{n}");
        }
        assert!(Sleeping.habitable() && Kitchen.habitable() && !Bathroom.habitable());
        let mut s = Space::new("Den", Occupancy::Residential, 10.0);
        assert_eq!(s.room_use(), Living);
        s.use_ = Some(Sleeping);
        assert_eq!(s.room_use(), Sleeping);
        assert!(serde_json::to_string(&s)
            .unwrap()
            .contains("\"room_use\":\"Sleeping\""));
    }

    #[test]
    fn space_area_follows_bounds() {
        let mut p = Project::sample();
        assert_eq!(p.spaces[0].area_m2(), 96.0);
        p.spaces[0].bounds = Some([0.0, 0.0, 10.0, 5.0]);
        assert_eq!(p.spaces[0].area_m2(), 50.0);
        p.spaces[0].bounds = None;
        assert_eq!(p.spaces[0].area_m2(), 96.0);
    }
    #[test]
    fn validate_rejects_non_door_egress_and_zero_area() {
        let mut p = Project::sample();
        let wall = p
            .elements
            .iter()
            .find(|e| e.name == "South wall")
            .unwrap()
            .id;
        p.spaces[0].egress_doors = vec![wall];
        p.spaces.push(Space::new("empty", Occupancy::Storage, 0.0));
        let errs = p.validate();
        assert_eq!(errs.len(), 2, "{errs:?}");
    }
    #[test]
    fn sample_is_deterministic() {
        let a = Project::sample();
        let b = Project::sample();
        assert_eq!(a, b);
        assert!(a.validate().is_empty());
    }
    #[test]
    fn element_deps_validated() {
        let mut p = Project::sample();
        let ids: Vec<ElementId> = p.elements.iter().map(|e| e.id).collect();
        // empty fields are not written, so legacy JSON stays byte-identical
        let j = serde_json::to_value(&p.elements[0]).unwrap();
        assert!(j.get("depends_on").is_none() && j.get("duration_days").is_none());
        p.elements[1].depends_on = vec![ids[0]];
        p.elements[1].duration_days = Some(3);
        assert!(p.validate().is_empty());
        assert_eq!(Project::from_json(&p.to_json().unwrap()).unwrap(), p);
        p.elements[2].depends_on = vec![ids[2], ElementId::new()];
        let errs: Vec<String> = p.validate().iter().map(|e| e.to_string()).collect();
        assert_eq!(errs.len(), 2, "{errs:?}");
        assert!(errs[0].contains("itself") && errs[1].contains("unknown element"));
        let mut p = Project::sample();
        p.elements[0].depends_on = vec![ids[2]];
        p.elements[1].depends_on = vec![ids[0]];
        p.elements[2].depends_on = vec![ids[1]];
        p.elements[3].depends_on = vec![ids[2]]; // downstream of the cycle, not on it
        let errs: Vec<String> = p.validate().iter().map(|e| e.to_string()).collect();
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert!(errs[0].contains("cycle (blocking 4"), "{errs:?}");
    }
    #[test]
    fn fixed_ids_rewrite_deps() {
        let mut p = Project::sample();
        let first = p.elements[0].id;
        p.elements[1].depends_on = vec![first];
        p.assign_fixed_ids(7 << 64);
        assert_eq!(p.elements[1].depends_on, vec![p.elements[0].id]);
        assert!(p.validate().is_empty());
    }
    #[test]
    fn openings_sorted() {
        let p = Project::sample();
        let wall = p
            .elements
            .iter()
            .find(|e| e.name == "North wall")
            .unwrap()
            .id;
        assert_eq!(p.openings_in(wall).len(), 1);
    }
}
