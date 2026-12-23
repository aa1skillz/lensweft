#![forbid(unsafe_code)]

//! A read-only port of the r3-3 browser layout oracle. This crate changes
//! neither the authored tree nor the execution order. Pins/Smart scoring
//! are deliberately separate from the automatic structured layout core.

use std::collections::BTreeSet;

pub mod arrowhead;
pub mod insertion_geometry;
pub mod metrics;
pub mod pinned;
mod pinned_labels;
pub mod preview_gap;
pub mod preview_issues;
pub mod projection;
pub mod routing;
pub mod smart;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    TopToBottom,
    LeftToRight,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Density {
    Compact,
    Normal,
    Spacious,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub id: String,
    /// Localized label chosen by the caller (no runtime values).
    pub label: String,
    pub kind: Kind,
}

/// Projected authored steps, not an executable workflow.
pub type FlowView = [Step];

#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    pub id: String,
    pub label: String,
    pub body: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Action,
    Call,
    If {
        then_body: Vec<Step>,
        else_body: Vec<Step>,
    },
    Switch {
        cases: Vec<Case>,
        default_body: Vec<Step>,
    },
    ForEach(Vec<Step>),
    While(Vec<Step>),
    Try {
        body: Vec<Step>,
        catch: Vec<Step>,
        finally: Vec<Step>,
    },
}

impl Kind {
    fn name(&self) -> &'static str {
        match self {
            Self::Action => "action",
            Self::Call => "call",
            Self::If { .. } => "if",
            Self::Switch { .. } => "switch",
            Self::ForEach(_) => "for_each",
            Self::While(_) => "while",
            Self::Try { .. } => "try",
        }
    }

    fn branches(&self) -> Vec<(&[Step], String, &str)> {
        fn arm<'a>(body: &'a [Step], key: &str, label: &'a str) -> (&'a [Step], String, &'a str) {
            (body, key.to_string(), label)
        }
        match self {
            Self::If {
                then_body,
                else_body,
            } => vec![
                arm(then_body.as_slice(), "then", "Then"),
                arm(else_body.as_slice(), "else", "Else"),
            ],
            Self::Switch {
                cases,
                default_body,
            } => cases
                .iter()
                .map(|case| {
                    (
                        case.body.as_slice(),
                        format!("case:{}", case.id),
                        case.label.as_str(),
                    )
                })
                .chain(std::iter::once(arm(
                    default_body.as_slice(),
                    "default",
                    "Default",
                )))
                .collect(),
            Self::ForEach(body) | Self::While(body) => vec![arm(body.as_slice(), "body", "Body")],
            Self::Try {
                body,
                catch,
                finally,
            } => vec![
                arm(body.as_slice(), "body", "Try"),
                arm(catch.as_slice(), "catch", "Catch"),
                arm(finally.as_slice(), "finally", "Finally"),
            ],
            _ => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub w: f64,
    pub h: f64,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Action,
    Call,
    Collapsed,
    Head,
    End,
    Empty,
    Join,
}
impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Self::Action => "action",
            Self::Call => "call",
            Self::Collapsed => "collapsed",
            Self::Head => "head",
            Self::End => "end",
            Self::Empty => "empty",
            Self::Join => "join",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Words {
    pub each: String,
    pub repeat: String,
    pub done: String,
    pub error: String,
    pub start: String,
    pub end: String,
    pub empty: String,
}
impl Default for Words {
    fn default() -> Self {
        Self {
            each: "Each item".into(),
            repeat: "Repeat".into(),
            done: "Done".into(),
            error: "On error".into(),
            start: "Start".into(),
            end: "End".into(),
            empty: "Empty".into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LayoutOpts {
    pub dir: Direction,
    pub density: Density,
    pub hierarchical: bool,
    pub collapsed: BTreeSet<String>,
    pub words: Words,
}
impl Default for LayoutOpts {
    fn default() -> Self {
        Self {
            dir: Direction::TopToBottom,
            density: Density::Normal,
            hierarchical: false,
            collapsed: BTreeSet::new(),
            words: Words::default(),
        }
    }
}

pub trait TextMeasure {
    fn width(&self, label: &str) -> f64;
    fn size_of(&self, _node: &Step, _role: Role, _default: Size) -> Option<Size> {
        None
    }
    fn branch_label(&self, _node: &Step, _key: &str, default: &str) -> String {
        default.to_owned()
    }
}

/// Browser-oracle fallback: JS String.length counts UTF-16 code units.
pub struct OracleText;
impl TextMeasure for OracleText {
    fn width(&self, label: &str) -> f64 {
        ((label.encode_utf16().count() as f64) * 6.4).ceil() + 10.
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlacedNode {
    pub id: String,
    pub role: Role,
    pub kind: &'static str,
    pub label: Option<String>,
    pub bounds: Rect,
    pub depth: usize,
    pub block: Option<&'static str>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    pub id: String,
    pub from: String,
    pub to: String,
    pub kind: &'static str,
    pub label: Option<String>,
    pub points: Vec<Point>,
    pub label_box: Option<Rect>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Scope {
    pub id: String,
    pub kind: &'static str,
    pub label: String,
    pub bounds: Rect,
    pub depth: usize,
    pub members: Vec<String>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Placement {
    pub direction: Direction,
    pub density: Density,
    pub hierarchical: bool,
    pub size: Size,
    pub nodes: Vec<PlacedNode>,
    pub scopes: Vec<Scope>,
    pending: Vec<Wire>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub direction: Direction,
    pub density: Density,
    pub hierarchical: bool,
    pub size: Size,
    pub nodes: Vec<PlacedNode>,
    pub scopes: Vec<Scope>,
    pub edges: Vec<Edge>,
}

#[derive(Clone, Copy)]
struct Spacing {
    gm: f64,
    gc: f64,
    pad: f64,
    w: f64,
    h: f64,
    hh: f64,
    lbl: f64,
}
impl Density {
    fn spacing(self) -> Spacing {
        match self {
            Self::Compact => Spacing {
                gm: 20.,
                gc: 20.,
                pad: 8.,
                w: 196.,
                h: 44.,
                hh: 30.,
                lbl: 14.,
            },
            Self::Normal => Spacing {
                gm: 30.,
                gc: 28.,
                pad: 10.,
                w: 228.,
                h: 52.,
                hh: 32.,
                lbl: 15.,
            },
            Self::Spacious => Spacing {
                gm: 46.,
                gc: 44.,
                pad: 14.,
                w: 260.,
                h: 60.,
                hh: 36.,
                lbl: 16.,
            },
        }
    }
}

#[derive(Clone)]
struct Leaf {
    id: String,
    role: Role,
    kind: &'static str,
    label: Option<String>,
    nc: f64,
    nm: f64,
}
struct Column {
    label: String,
    subtree: Block,
    anchor: f64,
}
struct Block {
    ax: f64,
    cw: f64,
    mh: f64,
    kind: BlockKind,
}
enum BlockKind {
    StackedIf {
        head: Leaf,
        cols: Vec<Column>,
        bus: f64,
        top: f64,
        lower_bus: f64,
        lower_top: f64,
        join_bus: f64,
        join: f64,
    },
    Leaf(Leaf),
    Seq(Vec<Block>),
    Scope {
        inner: Box<Block>,
        label: String,
        id: String,
        kind: &'static str,
        c0: f64,
        m0: f64,
    },
    Branch {
        head: Leaf,
        cols: Vec<Column>,
        off: f64,
        bus: f64,
        top: f64,
        join_bus: f64,
        join: f64,
    },
    Loop {
        head: Leaf,
        body: Box<Block>,
        label: String,
        ch: f64,
        ch_right: f64,
        top: f64,
        back: f64,
        join: f64,
    },
    Try {
        head: Leaf,
        trial: Box<Block>,
        catch: Box<Block>,
        finally: Option<Box<Block>>,
        t_left: f64,
        c_left: f64,
        f_left: f64,
        top: f64,
        bus: f64,
        tail: f64,
    },
}

pub struct BlockTree {
    root: Block,
    options: LayoutOpts,
}

struct Measure<'a> {
    stack_if: bool,
    opts: &'a LayoutOpts,
    text: &'a dyn TextMeasure,
    d: Spacing,
}
impl Measure<'_> {
    fn tb(&self) -> bool {
        self.opts.dir == Direction::TopToBottom
    }
    fn leaf(&self, step: Option<&Step>, role: Role, id: String, label: Option<String>) -> Leaf {
        let (w, h) = match role {
            Role::Head if !self.opts.hierarchical => (self.d.w, self.d.hh),
            Role::End => (76., 26.),
            Role::Empty => (104., 26.),
            Role::Join => (8., 8.),
            _ => (self.d.w, self.d.h),
        };
        let default = Size { w, h };
        let actual = step
            .and_then(|n| self.text.size_of(n, role, default))
            .filter(|s| s.w.is_finite() && s.h.is_finite() && s.w > 0. && s.h > 0.)
            .unwrap_or(default);
        let (nc, nm) = if self.tb() {
            (actual.w, actual.h)
        } else {
            (actual.h, actual.w)
        };
        Leaf {
            id,
            role,
            kind: step.map_or_else(|| role.name(), |n| n.kind.name()),
            label,
            nc,
            nm,
        }
    }
    fn owned_leaf(&self, node: &Step, role: Role) -> Leaf {
        let label = if node.label.is_empty() {
            node.kind.name().to_owned()
        } else {
            node.label.clone()
        };
        self.leaf(Some(node), role, node.id.clone(), Some(label))
    }
    fn as_block(leaf: Leaf) -> Block {
        Block {
            ax: leaf.nc / 2.,
            cw: leaf.nc,
            mh: leaf.nm,
            kind: BlockKind::Leaf(leaf),
        }
    }
    fn seq(&self, items: Vec<Block>) -> Block {
        let ax = items.iter().map(|i| i.ax).fold(0., f64::max);
        let right = items.iter().map(|i| i.cw - i.ax).fold(0., f64::max);
        let mh = items.iter().map(|i| i.mh).sum::<f64>()
            + self.d.gm * (items.len().saturating_sub(1) as f64);
        Block {
            ax,
            cw: ax + right,
            mh,
            kind: BlockKind::Seq(items),
        }
    }
    fn body(&self, body: &[Step], owner: &str, key: &str) -> Block {
        let mut items: Vec<_> = body.iter().map(|step| self.node(step)).collect();
        if items.is_empty() {
            items.push(Self::as_block(self.leaf(
                None,
                Role::Empty,
                format!("empty:{owner}:{key}"),
                Some(self.opts.words.empty.clone()),
            )));
        }
        self.seq(items)
    }
    fn scoped(&self, inner: Block, label: String, kind: &'static str, id: String) -> Block {
        let p = self.d.pad;
        let band = self.d.lbl + 6.;
        let (c0, m0) = if self.tb() {
            (p, p + band)
        } else {
            (p + band, p)
        };
        Block {
            ax: c0 + inner.ax,
            cw: inner.cw + c0 + p,
            mh: inner.mh + m0 + p,
            kind: BlockKind::Scope {
                inner: Box::new(inner),
                label,
                id,
                kind,
                c0,
                m0,
            },
        }
    }
    fn label_main(&self, label: &str) -> f64 {
        if self.tb() {
            self.d.lbl + 6.
        } else {
            self.text.width(label).min(150.) + 10.
        }
    }
    fn label_cross(&self, label: &str) -> f64 {
        if self.tb() {
            self.text.width(label).min(150.) + 8.
        } else {
            self.d.lbl + 6.
        }
    }
    fn node(&self, n: &Step) -> Block {
        let arms = n.kind.branches();
        let hier = self.opts.hierarchical;
        let d = self.d;
        if arms.is_empty() || self.opts.collapsed.contains(&n.id) {
            let role = if !arms.is_empty() {
                Role::Collapsed
            } else if matches!(n.kind, Kind::Call) {
                Role::Call
            } else {
                Role::Action
            };
            return Self::as_block(self.owned_leaf(n, role));
        }
        let head = self.owned_leaf(n, Role::Head);
        match &n.kind {
            Kind::If { .. } | Kind::Switch { .. } => {
                let mut x = 0.;
                let cols: Vec<_> = arms
                    .into_iter()
                    .map(|(body, key, default)| {
                        let label = self.text.branch_label(n, &key, default);
                        let t = self.body(body, &n.id, &key);
                        let subtree = if hier {
                            self.scoped(t, label.clone(), "branch", format!("scope:{}:{key}", n.id))
                        } else {
                            t
                        };
                        let anchor = x + subtree.ax;
                        let extra = if hier || !self.tb() {
                            0.
                        } else {
                            self.label_cross(&label)
                        };
                        x += subtree.ax + (subtree.cw - subtree.ax).max(extra) + d.gc;
                        Column {
                            label,
                            subtree,
                            anchor,
                        }
                    })
                    .collect();
                let span = x - d.gc;
                let mid = (cols[0].anchor + cols[cols.len() - 1].anchor) / 2.;
                let ax = mid.max(head.nc / 2.);
                let off = ax - mid;
                let cw = ax + (span - mid).max(head.nc / 2.);
                let lm = if hier {
                    0.
                } else {
                    cols.iter()
                        .map(|c| {
                            if self.tb() {
                                d.lbl + 4.
                            } else {
                                (self.label_main(&c.label) - d.gm / 2.).max(0.)
                            }
                        })
                        .fold(0., f64::max)
                };
                let bus = head.nm + d.gm / 2.;
                let top = bus + d.gm / 2. + lm;
                if self.stack_if && matches!(n.kind, Kind::If { .. }) {
                    // Both subtrees share an axis. Reserve a dedicated return
                    // gutter on each side, outside even a nested fork's buses.
                    let left = cols
                        .iter()
                        .map(|c| c.subtree.ax)
                        .fold(head.nc / 2., f64::max);
                    let right = cols
                        .iter()
                        .map(|c| (c.subtree.cw - c.subtree.ax).max(self.label_cross(&c.label)))
                        .fold(head.nc / 2., f64::max);
                    let lower_bus = top + cols[0].subtree.mh + d.gm;
                    let lower_top = lower_bus + d.gm / 2. + lm;
                    let join_bus = lower_top + cols[1].subtree.mh + d.gm / 2.;
                    let join = join_bus + d.gm / 2.;
                    return Block {
                        ax: left + d.gc,
                        cw: left + right + 2. * d.gc,
                        mh: join + 8.,
                        kind: BlockKind::StackedIf {
                            head,
                            cols,
                            bus,
                            top,
                            lower_bus,
                            lower_top,
                            join_bus,
                            join,
                        },
                    };
                }
                let join_bus =
                    top + cols.iter().map(|c| c.subtree.mh).fold(0., f64::max) + d.gm / 2.;
                let join = join_bus + d.gm / 2.;
                Block {
                    ax,
                    cw,
                    mh: join + 8.,
                    kind: BlockKind::Branch {
                        head,
                        cols,
                        off,
                        bus,
                        top,
                        join_bus,
                        join,
                    },
                }
            }
            Kind::ForEach(body) | Kind::While(body) => {
                let t = self.body(body, &n.id, "body");
                let t = if hier {
                    self.scoped(t, "Body".into(), "loop", format!("scope:{}:body", n.id))
                } else {
                    t
                };
                let ch = d.gc;
                let ch_right = if self.tb() && !hier {
                    ch.max(self.text.width(&self.opts.words.done) + 14.)
                } else {
                    ch
                };
                let ax = ch + t.ax.max(head.nc / 2.);
                let cw = ax + ch_right + (t.cw - t.ax).max(head.nc / 2.);
                let label = if matches!(n.kind, Kind::ForEach(_)) {
                    self.opts.words.each.clone()
                } else {
                    self.opts.words.repeat.clone()
                };
                let lm = if hier {
                    0.
                } else if self.tb() {
                    d.lbl + 4.
                } else {
                    (self.label_main(&label) - d.gm).max(0.)
                };
                let top = head.nm + d.gm + lm;
                let back = top + t.mh + d.gm / 2.;
                let join = back + d.gm / 2. + 4.;
                Block {
                    ax,
                    cw,
                    mh: join + 8.,
                    kind: BlockKind::Loop {
                        head,
                        body: Box::new(t),
                        label,
                        ch,
                        ch_right,
                        top,
                        back,
                        join,
                    },
                }
            }
            Kind::Try {
                body,
                catch,
                finally,
            } => {
                let trial = self.scoped(
                    self.body(body, &n.id, "body"),
                    "Try".into(),
                    "try",
                    format!("scope:{}:try", n.id),
                );
                let catch = self.scoped(
                    self.body(catch, &n.id, "catch"),
                    "Catch".into(),
                    "catch",
                    format!("scope:{}:catch", n.id),
                );
                let finally = (!finally.is_empty()).then(|| {
                    self.scoped(
                        self.body(finally, &n.id, "finally"),
                        "Finally".into(),
                        "finally",
                        format!("scope:{}:finally", n.id),
                    )
                });
                let ax = trial
                    .ax
                    .max(head.nc / 2.)
                    .max(finally.as_ref().map_or(0., |b| b.ax));
                let t_left = ax - trial.ax;
                let e_left = if self.tb() {
                    (self.label_cross(&self.opts.words.error) - d.gc / 2.).max(0.)
                } else {
                    0.
                };
                let c_left =
                    (t_left + trial.cw + d.gc).max(ax + head.nc / 2. + d.gc + e_left - catch.ax);
                let f_left = finally.as_ref().map_or(0., |b| ax - b.ax);
                let cw = (c_left + catch.cw)
                    .max(ax + head.nc / 2.)
                    .max(finally.as_ref().map_or(0., |b| f_left + b.cw));
                let err_room = if self.tb() {
                    0.
                } else {
                    (self.label_main(&self.opts.words.error) - d.gm).max(0.)
                };
                let top = head.nm + d.gm + err_room;
                let col_end = top + trial.mh.max(catch.mh);
                let bus = col_end + d.gm / 2.;
                let tail = col_end + d.gm;
                let mh = tail + finally.as_ref().map_or(8., |b| b.mh);
                Block {
                    ax,
                    cw,
                    mh,
                    kind: BlockKind::Try {
                        head,
                        trial: Box::new(trial),
                        catch: Box::new(catch),
                        finally: finally.map(Box::new),
                        t_left,
                        c_left,
                        f_left,
                        top,
                        bus,
                        tail,
                    },
                }
            }
            _ => unreachable!("only structured steps have arms"),
        }
    }
}

pub fn measure(body: &FlowView, opts: &LayoutOpts, text: &dyn TextMeasure) -> BlockTree {
    measure_variant(body, opts, text, false)
}

fn measure_variant(
    body: &FlowView,
    opts: &LayoutOpts,
    text: &dyn TextMeasure,
    stack_if: bool,
) -> BlockTree {
    let measure = Measure {
        stack_if,
        opts,
        text,
        d: opts.density.spacing(),
    };
    let start = Measure::as_block(measure.leaf(
        None,
        Role::End,
        "__start".into(),
        Some(opts.words.start.clone()),
    ));
    let end = Measure::as_block(measure.leaf(
        None,
        Role::End,
        "__end".into(),
        Some(opts.words.end.clone()),
    ));
    let items = std::iter::once(start)
        .chain(body.iter().map(|n| measure.node(n)))
        .chain(std::iter::once(end))
        .collect();
    BlockTree {
        root: measure.seq(items),
        options: opts.clone(),
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Wire {
    from: String,
    to: String,
    kind: &'static str,
    points: Vec<(f64, f64)>,
    label: Option<(String, (f64, f64), bool)>,
}
struct Port {
    id: String,
    c: f64,
    m: f64,
}
struct Ports {
    entry: Port,
    exit: Port,
    members: Vec<String>,
}

fn world(dir: Direction, c: f64, m: f64) -> Point {
    match dir {
        Direction::TopToBottom => Point { x: c, y: m },
        Direction::LeftToRight => Point { x: m, y: c },
    }
}
fn rect(dir: Direction, c: f64, m: f64, wc: f64, hm: f64) -> Rect {
    let Point { x, y } = world(dir, c, m);
    let (w, h) = match dir {
        Direction::TopToBottom => (wc, hm),
        Direction::LeftToRight => (hm, wc),
    };
    Rect { x, y, w, h }
}
impl Placement {
    fn node(
        &mut self,
        leaf: &Leaf,
        c: f64,
        m: f64,
        depth: usize,
        block: Option<&'static str>,
    ) -> Ports {
        self.nodes.push(PlacedNode {
            id: leaf.id.clone(),
            role: leaf.role,
            kind: leaf.kind,
            label: leaf.label.clone(),
            bounds: rect(self.direction, c, m, leaf.nc, leaf.nm),
            depth,
            block,
        });
        let c = c + leaf.nc / 2.;
        Ports {
            entry: Port {
                id: leaf.id.clone(),
                c,
                m,
            },
            exit: Port {
                id: leaf.id.clone(),
                c,
                m: m + leaf.nm,
            },
            members: vec![leaf.id.clone()],
        }
    }
    fn wire(
        &mut self,
        from: &str,
        to: &str,
        kind: &'static str,
        points: &[(f64, f64)],
        label: Option<(&str, (f64, f64), bool)>,
    ) {
        self.pending.push(Wire {
            from: from.to_owned(),
            to: to.to_owned(),
            kind,
            points: points.to_vec(),
            label: label
                .filter(|(l, _, _)| !l.is_empty())
                .map(|(l, p, a)| (l.to_owned(), p, a)),
        });
    }
    fn join(&mut self, id: &str, c: f64, m: f64, depth: usize) -> Ports {
        self.node(
            &Leaf {
                id: format!("join:{id}"),
                role: Role::Join,
                kind: "join",
                label: None,
                nc: 8.,
                nm: 8.,
            },
            c,
            m,
            depth,
            None,
        )
    }
    fn place_block(
        &mut self,
        block: &Block,
        c0: f64,
        m0: f64,
        depth: usize,
        opts: &LayoutOpts,
    ) -> Ports {
        let d = self.density.spacing();
        let ax = c0 + block.ax;
        let hier = self.hierarchical;
        match &block.kind {
            BlockKind::Leaf(leaf) => self.node(leaf, c0, m0, depth, None),
            BlockKind::Seq(items) => {
                let mut m = m0;
                let mut first = None;
                let mut prev: Option<Port> = None;
                let mut members = Vec::new();
                for item in items {
                    let r = self.place_block(item, ax - item.ax, m, depth, opts);
                    if let Some(previous) = prev {
                        self.wire(
                            &previous.id,
                            &r.entry.id,
                            "seq",
                            &[(previous.c, previous.m), (r.entry.c, r.entry.m)],
                            None,
                        );
                    }
                    if first.is_none() {
                        first = Some(r.entry);
                    }
                    prev = Some(r.exit);
                    members.extend(r.members);
                    m += item.mh + d.gm;
                }
                Ports {
                    entry: first.expect("measured sequence is nonempty"),
                    exit: prev.expect("measured sequence is nonempty"),
                    members,
                }
            }
            BlockKind::Scope {
                inner,
                label,
                id,
                kind,
                c0: pad_c,
                m0: pad_m,
            } => {
                let index = self.scopes.len();
                self.scopes.push(Scope {
                    id: id.clone(),
                    kind,
                    label: label.clone(),
                    bounds: rect(self.direction, c0, m0, block.cw, block.mh),
                    depth,
                    members: Vec::new(),
                });
                let r = self.place_block(inner, c0 + pad_c, m0 + pad_m, depth, opts);
                self.scopes[index].members = r.members.clone();
                r
            }
            BlockKind::StackedIf {
                head,
                cols,
                bus,
                top,
                lower_bus,
                lower_top,
                join_bus,
                join,
            } => {
                let h = self.node(head, ax - head.nc / 2., m0, depth, Some("branch"));
                let j = self.join(&head.id, ax - 4., m0 + join, depth);
                let mut members = h.members;
                members.extend(j.members);
                let mut arm = |col: &Column, at: f64| {
                    self.place_block(&col.subtree, ax - col.subtree.ax, m0 + at, depth + 1, opts)
                };
                let upper = arm(&cols[0], *top);
                let lower = arm(&cols[1], *lower_top);
                members.extend(upper.members);
                members.extend(lower.members);
                let left = c0 + d.gc / 2.;
                let right = c0 + block.cw - d.gc / 2.;
                let start = (ax, m0 + head.nm);
                let end = (ax, m0 + join);
                let turn = m0 + lower_bus - d.gm / 2.;
                self.wire(
                    &head.id,
                    &upper.entry.id,
                    "branch",
                    &[start, (ax, upper.entry.m)],
                    Some((&cols[0].label, (ax, m0 + bus + 2.), false)),
                );
                self.wire(
                    &upper.exit.id,
                    &j.entry.id,
                    "merge",
                    &[
                        (ax, upper.exit.m),
                        (ax, turn),
                        (right, turn),
                        (right, m0 + join_bus),
                        (ax, m0 + join_bus),
                        end,
                    ],
                    None,
                );
                self.wire(
                    &head.id,
                    &lower.entry.id,
                    "branch",
                    &[
                        start,
                        (ax, m0 + bus),
                        (left, m0 + bus),
                        (left, m0 + lower_bus),
                        (ax, m0 + lower_bus),
                        (ax, lower.entry.m),
                    ],
                    Some((&cols[1].label, (ax, m0 + lower_bus + 2.), false)),
                );
                self.wire(
                    &lower.exit.id,
                    &j.entry.id,
                    "merge",
                    &[(ax, lower.exit.m), end],
                    None,
                );
                Ports {
                    entry: h.entry,
                    exit: j.exit,
                    members,
                }
            }
            BlockKind::Branch {
                head,
                cols,
                off,
                bus,
                top,
                join_bus,
                join,
            } => {
                let h = self.node(head, ax - head.nc / 2., m0, depth, Some("branch"));
                let j = self.join(&head.id, ax - 4., m0 + join, depth);
                let mut members = h.members;
                members.extend(j.members);
                for col in cols {
                    let a = c0 + off + col.anchor;
                    let r = self.place_block(
                        &col.subtree,
                        a - col.subtree.ax,
                        m0 + top,
                        depth + 1,
                        opts,
                    );
                    members.extend(r.members);
                    self.wire(
                        &head.id,
                        &r.entry.id,
                        "branch",
                        &[
                            (ax, m0 + head.nm),
                            (ax, m0 + bus),
                            (a, m0 + bus),
                            (a, r.entry.m),
                        ],
                        (!hier).then_some((col.label.as_str(), (a, m0 + bus + 2.), false)),
                    );
                    self.wire(
                        &r.exit.id,
                        &j.entry.id,
                        "merge",
                        &[
                            (a, r.exit.m),
                            (a, m0 + join_bus),
                            (ax, m0 + join_bus),
                            (ax, m0 + join),
                        ],
                        None,
                    );
                }
                Ports {
                    entry: h.entry,
                    exit: j.exit,
                    members,
                }
            }
            BlockKind::Loop {
                head,
                body,
                label,
                ch,
                ch_right,
                top,
                back,
                join,
            } => {
                let hc = ax - head.nc / 2.;
                let h = self.node(head, hc, m0, depth, Some("loop"));
                let r = self.place_block(body, ax - body.ax, m0 + top, depth + 1, opts);
                let j = self.join(&head.id, ax - 4., m0 + join, depth);
                let mid = m0 + head.nm / 2.;
                let left = c0 + ch / 2.;
                let right = c0 + block.cw - ch_right / 2.;
                self.wire(
                    &head.id,
                    &r.entry.id,
                    "branch",
                    &[(ax, m0 + head.nm), (ax, r.entry.m)],
                    (!hier).then_some((label.as_str(), (ax, m0 + head.nm + 2.), false)),
                );
                self.wire(
                    &r.exit.id,
                    &head.id,
                    "loop",
                    &[
                        (ax, r.exit.m),
                        (ax, m0 + back),
                        (left, m0 + back),
                        (left, mid),
                        (hc, mid),
                    ],
                    None,
                );
                self.wire(
                    &head.id,
                    &j.entry.id,
                    "exit",
                    &[
                        (hc + head.nc, mid),
                        (right, mid),
                        (right, m0 + join + 4.),
                        (ax + 4., m0 + join + 4.),
                    ],
                    (!hier).then_some((opts.words.done.as_str(), (hc + head.nc, mid), true)),
                );
                let mut members = h.members;
                members.extend(r.members);
                members.extend(j.members);
                Ports {
                    entry: h.entry,
                    exit: j.exit,
                    members,
                }
            }
            BlockKind::Try {
                head,
                trial,
                catch,
                finally,
                t_left,
                c_left,
                f_left,
                top,
                bus,
                tail,
            } => {
                let hc = ax - head.nc / 2.;
                let h = self.node(head, hc, m0, depth, Some("try"));
                let rt = self.place_block(trial, c0 + t_left, m0 + top, depth + 1, opts);
                let rc = self.place_block(catch, c0 + c_left, m0 + top, depth + 1, opts);
                let mid = m0 + head.nm / 2.;
                let ca = c0 + c_left + catch.ax;
                self.wire(
                    &head.id,
                    &rt.entry.id,
                    "branch",
                    &[(ax, m0 + head.nm), (ax, rt.entry.m)],
                    None,
                );
                self.wire(
                    &head.id,
                    &rc.entry.id,
                    "error",
                    &[(hc + head.nc, mid), (ca, mid), (ca, rc.entry.m)],
                    Some((opts.words.error.as_str(), (hc + head.nc, mid), true)),
                );
                let tail = if let Some(finally) = finally {
                    self.place_block(finally, c0 + f_left, m0 + tail, depth + 1, opts)
                } else {
                    self.join(&head.id, ax - 4., m0 + tail, depth)
                };
                self.wire(
                    &rt.exit.id,
                    &tail.entry.id,
                    "merge",
                    &[(ax, rt.exit.m), (ax, tail.entry.m)],
                    None,
                );
                self.wire(
                    &rc.exit.id,
                    &tail.entry.id,
                    "merge",
                    &[
                        (ca, rc.exit.m),
                        (ca, m0 + bus),
                        (ax, m0 + bus),
                        (ax, tail.entry.m),
                    ],
                    None,
                );
                let mut members = h.members;
                members.extend(rt.members);
                members.extend(rc.members);
                members.extend(tail.members);
                Ports {
                    entry: h.entry,
                    exit: tail.exit,
                    members,
                }
            }
        }
    }
}

/// Place the measured tree without access to source document state.
pub fn place(tree: &BlockTree) -> Placement {
    const MARGIN: f64 = 24.;
    let opts = &tree.options;
    let projected = rect(opts.dir, 0., 0., tree.root.cw, tree.root.mh);
    let mut out = Placement {
        direction: opts.dir,
        density: opts.density,
        hierarchical: opts.hierarchical,
        size: Size {
            w: (projected.w + 2. * MARGIN).ceil(),
            h: (projected.h + 2. * MARGIN).ceil(),
        },
        nodes: Vec::new(),
        scopes: Vec::new(),
        pending: Vec::new(),
    };
    out.place_block(&tree.root, MARGIN, MARGIN, 0, opts);
    out
}

fn clean(points: impl Iterator<Item = Point>) -> Vec<Point> {
    let half = |x: f64| (x * 2. + 0.5).floor() / 2.;
    let mut out = Vec::new();
    for Point { x, y } in points {
        let p = Point {
            x: half(x),
            y: half(y),
        };
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    for i in (1..out.len().saturating_sub(1)).rev() {
        let a = out[i - 1];
        let b = out[i];
        let c = out[i + 1];
        if (a.x == b.x && b.x == c.x) || (a.y == b.y && b.y == c.y) {
            out.remove(i);
        }
    }
    out
}

/// Resolve orthogonal channels and label rectangles in screen coordinates.
/// No manual/pinned routing is performed by this automatic pass.
pub fn route(p: &Placement, text: &dyn TextMeasure) -> Vec<Edge> {
    p.pending
        .iter()
        .enumerate()
        .map(|(i, wire)| {
            let label_box = wire.label.as_ref().map(|(label, (c, m), across)| {
                let Point { x, y } = world(p.direction, *c, *m);
                let h = p.density.spacing().lbl;
                let w = text.width(label);
                if (p.direction == Direction::TopToBottom) != *across {
                    Rect {
                        x: x + 5.,
                        y: y + 2.,
                        w,
                        h,
                    }
                } else {
                    Rect {
                        x: x + 4.,
                        y: y - h - 3.,
                        w,
                        h,
                    }
                }
            });
            Edge {
                id: format!("e{i}"),
                from: wire.from.clone(),
                to: wire.to.clone(),
                kind: wire.kind,
                label: wire.label.as_ref().map(|(s, _, _)| s.clone()),
                points: clean(wire.points.iter().map(|&(c, m)| world(p.direction, c, m))),
                label_box,
            }
        })
        .collect()
}

pub fn layout(body: &FlowView, opts: &LayoutOpts, text: &dyn TextMeasure) -> Layout {
    routed_layout(&measure(body, opts, text), text)
}

fn routed_layout(tree: &BlockTree, text: &dyn TextMeasure) -> Layout {
    let placement = place(tree);
    let edges = route(&placement, text);
    Layout {
        direction: placement.direction,
        density: placement.density,
        hierarchical: placement.hierarchical,
        size: placement.size,
        nodes: placement.nodes,
        scopes: placement.scopes,
        edges,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(id: &str, kind: Kind) -> Step {
        Step {
            id: id.into(),
            label: id.into(),
            kind,
        }
    }

    #[test]
    fn oracle_linear_five_and_empty_root() {
        let body = (0..5)
            .map(|i| step(&format!("s{i}"), Kind::Action))
            .collect::<Vec<_>>();
        let mut opts = LayoutOpts::default();
        let tb = layout(&body, &opts, &OracleText);
        assert_eq!(tb.size, Size { w: 276., h: 540. });
        assert_eq!((tb.nodes.len(), tb.edges.len(), tb.scopes.len()), (7, 6, 0));
        assert_eq!(
            tb.edges[0].points,
            vec![Point { x: 138., y: 50. }, Point { x: 138., y: 80. }]
        );
        opts.dir = Direction::LeftToRight;
        opts.density = Density::Compact;
        let lr = layout(&body, &opts, &OracleText);
        assert_eq!(lr.size, Size { w: 1300., h: 92. });
        let empty = layout(&[], &LayoutOpts::default(), &OracleText);
        assert_eq!(empty.nodes.len(), 2);
        assert_eq!(empty.edges.len(), 1);
    }

    #[test]
    fn hierarchy_loop_and_collapsed_scope_have_stable_roles() {
        let node = step("while", Kind::While(vec![step("child", Kind::Call)]));
        let mut opts = LayoutOpts {
            hierarchical: true,
            ..LayoutOpts::default()
        };
        let looped = layout(std::slice::from_ref(&node), &opts, &OracleText);
        assert_eq!(looped.scopes[0].members, vec!["child".to_string()]);
        assert!(
            looped
                .edges
                .iter()
                .any(|e| e.kind == "loop" && e.to == "while")
        );
        assert_eq!(
            looped,
            layout(std::slice::from_ref(&node), &opts, &OracleText)
        );
        opts.collapsed.insert("while".into());
        let collapsed = layout(&[node], &opts, &OracleText);
        assert_eq!(collapsed.nodes[1].role, Role::Collapsed);
        assert_eq!(collapsed.nodes.len(), 3);
        assert!(collapsed.scopes.is_empty());
    }
}
