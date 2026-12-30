//! Compare preserves the original cells of both tables in one result.
use super::*;
use crate::workflow::group_join::exact_label_token;
pub use lensweft_catalog::COMPARE_VERSION;

pub const MAX_COMPARE_VALUES: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompareRows {
    Different,
    All,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompareValue {
    pub left: ColumnRef,
    pub right: ColumnRef,
    pub compare: JoinCompare,
    pub label: String,
    pub left_name: String,
    pub right_name: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompareStatus {
    pub name: String,
    pub only_left: String,
    pub only_right: String,
    pub same: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompareTables {
    pub pairs: Vec<JoinPair>,
    pub values: Vec<CompareValue>,
    pub rows: CompareRows,
    pub status: CompareStatus,
}

impl CompareTables {
    /// Key columns followed by value columns, for each source.
    pub fn references(&self) -> [Vec<&ColumnRef>; 2] {
        [
            self.pairs
                .iter()
                .map(|p| &p.left)
                .chain(self.values.iter().map(|v| &v.left))
                .collect(),
            self.pairs
                .iter()
                .map(|p| &p.right)
                .chain(self.values.iter().map(|v| &v.right))
                .collect(),
        ]
    }

    pub fn result_names<'a>(
        &'a self,
        keys: impl Iterator<Item = &'a str>,
    ) -> impl Iterator<Item = &'a str> {
        keys.chain(
            self.values
                .iter()
                .flat_map(|v| [v.left_name.as_str(), v.right_name.as_str()]),
        )
        .chain([self.status.name.as_str()])
    }

    fn check_names<'a>(&'a self, keys: impl Iterator<Item = &'a str>) -> Checked<()> {
        let mut taken = HashSet::new();
        for (i, name) in self.result_names(keys).enumerate() {
            if !exact_label_token(name) {
                return Err(at(TypedJoinIssue::Shape, i));
            }
            if !taken.insert(name) {
                return Err(at(TypedJoinIssue::SameName, i));
            }
        }
        Ok(())
    }

    pub fn check(&self) -> Checked<()> {
        use TypedJoinIssue as E;
        if !(1..=MAX_JOIN_PAIRS).contains(&self.pairs.len())
            || self.values.len() > MAX_COMPARE_VALUES
        {
            return Err(E::Count.into());
        }
        let [left, right] = self.references();
        check_side(left.into_iter().enumerate(), E::Left)?;
        check_side(right.into_iter().enumerate(), E::Right)?;
        for (i, p) in self.pairs.iter().enumerate() {
            if self.pairs[..i]
                .iter()
                .any(|q| p.left.same_identity(&q.left) || p.right.same_identity(&q.right))
            {
                return Err(at(E::Repeated, i));
            }
        }
        let s = &self.status;
        let mut states = HashSet::new();
        for text in [&s.only_left, &s.only_right, &s.same] {
            if !exact_label_token(text) {
                return Err(E::Shape.into());
            }
            if !states.insert(text) {
                return Err(E::Repeated.into());
            }
        }
        for (i, v) in self.values.iter().enumerate() {
            if !exact_label_token(&v.label) {
                return Err(at(E::Shape, i));
            }
            // A row that differs only here carries just this label, so it must
            // not read like "same", like a one-sided row or like another value.
            if !states.insert(&v.label) {
                return Err(at(E::Repeated, i));
            }
        }
        self.check_names(self.pairs.iter().filter_map(|p| p.left.saved_name()))
    }

    fn encode(&self, columns: &[ColumnRef]) -> Checked<JsonLiteral> {
        let n = self.pairs.len();
        let (left, right) = columns.split_at(n + self.values.len());
        let pair = |i: usize, compare: JoinCompare| json!({"left":column_json(&left[i]),"right":column_json(&right[i]),"compare":compare.to_json()});
        let pairs: Vec<_> = self
            .pairs
            .iter()
            .enumerate()
            .map(|(i, p)| pair(i, p.compare))
            .collect();
        let values: Vec<_> = self
            .values
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let mut item = pair(n + i, v.compare);
                item["label"] = json!(v.label);
                item["left_name"] = json!(v.left_name);
                item["right_name"] = json!(v.right_name);
                item
            })
            .collect();
        let rows = match self.rows {
            CompareRows::Different => "different",
            CompareRows::All => "all",
        };
        let s = &self.status;
        let literal=JsonLiteral::from_projected(json!({"pairs":pairs,"values":values,"rows":rows,
            "status":{"name":s.name,"only_left":s.only_left,"only_right":s.only_right,"same":s.same}
        })).map_err(|_|TypedJoinIssue::Shape)?;
        if literal.compact_wire_bytes() > MAX_CONFIG_BYTES {
            return Err(TypedJoinIssue::TooLarge.into());
        }
        Ok(literal)
    }

    fn decode(literal: &JsonLiteral) -> Option<Self> {
        if literal.compact_wire_bytes() > MAX_CONFIG_BYTES {
            return None;
        }
        let root = closed(literal.as_value(), &["pairs", "values", "rows", "status"])?;
        let pairs = root["pairs"].as_array()?;
        let values = root["values"].as_array()?;
        if pairs.len() > MAX_JOIN_PAIRS || values.len() > MAX_COMPARE_VALUES {
            return None;
        }
        let s = closed(
            &root["status"],
            &["name", "only_left", "only_right", "same"],
        )?;
        let config = Self {
            pairs: pairs
                .iter()
                .map(|p| {
                    let p = closed(p, &["left", "right", "compare"])?;
                    Some(JoinPair {
                        left: column_from_json(&p["left"])?,
                        right: column_from_json(&p["right"])?,
                        compare: JoinCompare::from_json(&p["compare"])?,
                    })
                })
                .collect::<Option<_>>()?,
            values: values
                .iter()
                .map(|v| {
                    let v = closed(
                        v,
                        &[
                            "left",
                            "right",
                            "compare",
                            "label",
                            "left_name",
                            "right_name",
                        ],
                    )?;
                    Some(CompareValue {
                        left: column_from_json(&v["left"])?,
                        right: column_from_json(&v["right"])?,
                        compare: JoinCompare::from_json(&v["compare"])?,
                        label: v["label"].as_str()?.into(),
                        left_name: v["left_name"].as_str()?.into(),
                        right_name: v["right_name"].as_str()?.into(),
                    })
                })
                .collect::<Option<_>>()?,
            rows: match root["rows"].as_str()? {
                "different" => CompareRows::Different,
                "all" => CompareRows::All,
                _ => return None,
            },
            status: CompareStatus {
                name: s["name"].as_str()?.into(),
                only_left: s["only_left"].as_str()?.into(),
                only_right: s["only_right"].as_str()?.into(),
                same: s["same"].as_str()?.into(),
            },
        };
        config.check().ok()?;
        Some(config)
    }

    pub(in crate::workflow) fn action(
        &self,
        document: &WorkflowDocument,
        sources: [&Id; 2],
        table: &Id,
        declare: &[Variable],
        current: [&AuthenticatedSchema<'_>; 2],
    ) -> Checked<Action> {
        use TypedJoinIssue as E;
        self.check()?;
        let [left, right] = sources;
        if left == right {
            return Err(E::SameTable.into());
        }
        if sources.contains(&table) || !writes_table(document, declare, table) {
            return Err(E::Destination.into());
        }
        let rules: Vec<_> = self
            .pairs
            .iter()
            .map(|p| p.compare)
            .chain(self.values.iter().map(|v| v.compare))
            .collect();
        let mut named = Vec::new();
        for (side, refs) in self.references().into_iter().enumerate() {
            verify_typed_columns(
                document,
                sources[side],
                current[side],
                refs.iter().copied(),
                |i, kind, _| rules[i].sides()[side].reads(kind),
            )
            .map_err(if side == 0 { E::Left } else { E::Right })?;
            named.extend(current[side].with_names(refs));
        }
        self.check_names(
            self.pairs
                .iter()
                .filter_map(|p| current[0].column_caption(&p.left)),
        )?;
        let options = encode_with_names(&named, |cols| self.encode(cols))?;
        Ok(Action::Catalog(Box::new(CatalogAction {
            id: ID,
            version: COMPARE_VERSION,
            bindings: Bindings {
                inputs: [
                    ("left".into(), Input::Variable(left.clone())),
                    ("right".into(), Input::Variable(right.clone())),
                    (OPTIONS.into(), Input::Json(options)),
                ]
                .into(),
                outputs: [("table".into(), table.clone())].into(),
            },
            text_parts: None,
            sort_columns: None,
        })))
    }
}

pub fn is_compare(id: &str, version: u32) -> bool {
    (id, version) == (ID, COMPARE_VERSION)
}

pub fn saved_compare(node: &CatalogAction) -> Option<CompareTables> {
    if !is_compare(node.id, node.version) {
        return None;
    }
    let Input::Json(literal) = node.bindings.inputs.get(OPTIONS)? else {
        return None;
    };
    CompareTables::decode(literal)
}
