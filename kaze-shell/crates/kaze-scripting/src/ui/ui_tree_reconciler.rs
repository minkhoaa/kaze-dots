use super::ui_tree::{UiTreeNode, UiTreeValue};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UiNodeId(u64);

#[derive(Clone, Debug, PartialEq)]
pub struct RetainedNode {
    pub id: UiNodeId,
    pub kind: String,
    pub key: String,
    pub props: BTreeMap<String, UiTreeValue>,
    pub children: Vec<RetainedNode>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiChange {
    Create {
        id: UiNodeId,
        kind: String,
        props: BTreeMap<String, UiTreeValue>,
    },
    SetProps {
        id: UiNodeId,
        props: BTreeMap<String, UiTreeValue>,
    },
    SetChildren {
        parent: Option<UiNodeId>,
        children: Vec<UiNodeId>,
    },
    Remove(UiNodeId),
}

#[derive(Default)]
pub struct UiTreeReconciler {
    root: Option<RetainedNode>,
    next_id: u64,
}

impl UiTreeReconciler {
    pub fn root(&self) -> Option<&RetainedNode> {
        self.root.as_ref()
    }
    pub fn apply(&mut self, tree: Option<UiTreeNode>) -> Vec<UiChange> {
        let mut changes = Vec::new();
        let old_root = self.root.take();
        let old_id = old_root.as_ref().map(|n| n.id);
        self.root = match tree {
            Some(tree) => Some(self.reconcile(old_root, tree, &mut changes)),
            None => {
                if let Some(old) = old_root {
                    remove(old, &mut changes);
                }
                None
            }
        };
        let root_id = self.root.as_ref().map(|n| n.id);
        if old_id != root_id {
            changes.push(UiChange::SetChildren {
                parent: None,
                children: root_id.into_iter().collect(),
            });
        }
        changes
    }

    fn reconcile(
        &mut self,
        old: Option<RetainedNode>,
        tree: UiTreeNode,
        changes: &mut Vec<UiChange>,
    ) -> RetainedNode {
        let retained = old.and_then(|node| {
            if node.kind == tree.kind && node.key == tree.key {
                Some(node)
            } else {
                remove(node, changes);
                None
            }
        });
        let (id, old_children) = if let Some(retained) = retained {
            if retained.props != tree.props {
                changes.push(UiChange::SetProps {
                    id: retained.id,
                    props: tree.props.clone(),
                });
            }
            (retained.id, retained.children)
        } else {
            self.next_id += 1;
            let id = UiNodeId(self.next_id);
            changes.push(UiChange::Create {
                id,
                kind: tree.kind.clone(),
                props: tree.props.clone(),
            });
            (id, Vec::new())
        };
        let old_order: Vec<_> = old_children.iter().map(|n| n.id).collect();
        let mut keyed = BTreeMap::<String, VecDeque<_>>::new();
        let mut unkeyed = VecDeque::new();
        for node in old_children {
            if node.key.is_empty() {
                unkeyed.push_back(node);
            } else {
                keyed.entry(node.key.clone()).or_default().push_back(node);
            }
        }
        let children: Vec<_> = tree
            .children
            .into_iter()
            .map(|next| {
                let old = if next.key.is_empty() {
                    unkeyed.pop_front()
                } else {
                    keyed.get_mut(&next.key).and_then(VecDeque::pop_front)
                };
                self.reconcile(old, next, changes)
            })
            .collect();
        for orphan in unkeyed.into_iter().chain(keyed.into_values().flatten()) {
            remove(orphan, changes);
        }
        let order: Vec<_> = children.iter().map(|n| n.id).collect();
        if order != old_order {
            changes.push(UiChange::SetChildren {
                parent: Some(id),
                children: order,
            });
        }
        RetainedNode {
            id,
            kind: tree.kind,
            key: tree.key,
            props: tree.props,
            children,
        }
    }
}

fn remove(node: RetainedNode, changes: &mut Vec<UiChange>) {
    for child in node.children {
        remove(child, changes);
    }
    changes.push(UiChange::Remove(node.id));
}
