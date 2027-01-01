//! The part of a workflow that a run needs when it ends after one step.
use crate::{Id, Node, WorkflowDocument};

impl WorkflowDocument {
    /// One staged action, without its surrounding control flow or producers.
    /// Only for an explicit trial with sample inputs. Never save this projection.
    pub fn action_only(&self, target: &Id) -> Option<Self> {
        let action = crate::all_nodes(&self.body)
            .find(|node| node.id() == target && matches!(node, Node::Action { .. }))?;
        Some(Self {
            body: vec![action.clone()],
            ..self.clone()
        })
    }

    /// This document with only what can run before `target`, and `target` itself
    /// with everything inside it. An If or a loop around the target keeps only
    /// the way to it: the other arm of the If is empty. The target or its
    /// container is the last step at every level.
    ///
    /// To run and to ask what the run needs, never to save: it has the identity
    /// and all variables of the whole document. None without such a step.
    pub fn up_to(&self, target: &Id) -> Option<Self> {
        Some(Self {
            id: self.id.clone(),
            revision: self.revision,
            variables: self.variables.clone(),
            body: cut(&self.body, target)?,
            is_subflow: self.is_subflow,
            subflows: self.subflows.clone(),
            callable: self.callable.clone(),
        })
    }
}

fn cut(nodes: &[Node], target: &Id) -> Option<Vec<Node>> {
    let (at, last) = nodes.iter().enumerate().find_map(|(at, node)| {
        if node.id() == target {
            return Some((at, node.clone()));
        }
        let around = match node {
            Node::Control { .. } | Node::Action { .. } | Node::Call { .. } => return None,
            Node::ForEach {
                id,
                items,
                item,
                cells,
                body,
            } => Node::ForEach {
                id: id.clone(),
                items: items.clone(),
                item: item.clone(),
                cells: cells.clone(),
                body: cut(body, target)?,
            },
            // With a step of the catch as the last one the body is empty. Then
            // nothing fails, and the run says that it did not come to the step.
            Node::Try {
                id,
                retry,
                body,
                catch_body,
            } => {
                let (body, catch_body) = cut_arms(body, catch_body, target)?;
                Node::Try {
                    id: id.clone(),
                    retry: *retry,
                    body,
                    catch_body,
                }
            }
            Node::If {
                id,
                condition,
                then_body,
                else_body,
            } => {
                let (then_body, else_body) = cut_arms(then_body, else_body, target)?;
                Node::If {
                    id: id.clone(),
                    condition: *condition,
                    then_body,
                    else_body,
                }
            }
            Node::IfV2 {
                id,
                condition,
                then_body,
                else_body,
            } => {
                let (then_body, else_body) = cut_arms(then_body, else_body, target)?;
                Node::IfV2 {
                    id: id.clone(),
                    condition: condition.clone(),
                    then_body,
                    else_body,
                }
            }
        };
        Some((at, around))
    })?;
    let mut kept = nodes[..at].to_vec();
    kept.push(last);
    Some(kept)
}

fn cut_arms(then_body: &[Node], else_body: &[Node], target: &Id) -> Option<(Vec<Node>, Vec<Node>)> {
    match cut(then_body, target) {
        Some(then_body) => Some((then_body, Vec::new())),
        None => Some((Vec::new(), cut(else_body, target)?)),
    }
}
