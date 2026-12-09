use crate::geometry::{Alignment, Axis, EdgeInsets, Rect, Size};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sizing {
    Fixed(f32),
    Fill,
    Flex(f32),
    Content,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LayoutNode {
    Leaf {
        size: Size,
    },
    Flex {
        axis: Axis,
        children: Vec<LayoutChild>,
        gap: f32,
        cross: Alignment,
        main: Alignment,
    },
    Stack {
        children: Vec<LayoutChild>,
    },
    Padding {
        insets: EdgeInsets,
        child: Box<LayoutNode>,
    },
    Spacer {
        flex: f32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutChild {
    pub node: LayoutNode,
    pub main: Sizing,
    pub cross: Sizing,
}

fn non_negative_finite(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

impl LayoutNode {
    pub fn row(children: Vec<LayoutChild>, gap: f32) -> Self {
        Self::Flex {
            axis: Axis::Horizontal,
            children,
            gap,
            cross: Alignment::Start,
            main: Alignment::Start,
        }
    }
    pub fn column(children: Vec<LayoutChild>, gap: f32) -> Self {
        Self::Flex {
            axis: Axis::Vertical,
            children,
            gap,
            cross: Alignment::Start,
            main: Alignment::Start,
        }
    }
    pub fn layout(&self, bounds: Rect) -> Vec<Rect> {
        match self {
            Self::Leaf { .. } | Self::Spacer { .. } => vec![bounds],
            Self::Padding { insets, child } => {
                let left = if insets.left.is_finite() {
                    insets.left
                } else {
                    0.0
                };
                let right = if insets.right.is_finite() {
                    insets.right
                } else {
                    0.0
                };
                let top = if insets.top.is_finite() {
                    insets.top
                } else {
                    0.0
                };
                let bottom = if insets.bottom.is_finite() {
                    insets.bottom
                } else {
                    0.0
                };
                child.layout(Rect {
                    x: bounds.x + left,
                    y: bounds.y + top,
                    width: (bounds.width - left - right).max(0.0),
                    height: (bounds.height - top - bottom).max(0.0),
                })
            }
            Self::Stack { children } => children
                .iter()
                .flat_map(|child| child.node.layout(bounds))
                .collect(),
            Self::Flex {
                axis,
                children,
                gap,
                cross,
                main,
            } => {
                let main_extent = non_negative_finite(if *axis == Axis::Horizontal {
                    bounds.width
                } else {
                    bounds.height
                });
                let cross_extent = non_negative_finite(if *axis == Axis::Horizontal {
                    bounds.height
                } else {
                    bounds.width
                });
                let gap = non_negative_finite(*gap);
                let gaps = gap * children.len().saturating_sub(1) as f32;
                let fixed: f32 = children
                    .iter()
                    .map(|child| match child.main {
                        Sizing::Fixed(value) => non_negative_finite(value),
                        Sizing::Content => match child.node {
                            LayoutNode::Leaf { size } => {
                                non_negative_finite(if *axis == Axis::Horizontal {
                                    size.width
                                } else {
                                    size.height
                                })
                            }
                            _ => 0.0,
                        },
                        _ => 0.0,
                    })
                    .sum();
                let weight: f32 = children
                    .iter()
                    .map(|child| match child.main {
                        Sizing::Flex(weight) => non_negative_finite(weight),
                        Sizing::Fill => 1.0,
                        _ => 0.0,
                    })
                    .sum();
                let valid_weight = weight.is_finite() && weight > 0.0;
                let free = (main_extent - gaps - fixed).max(0.0);
                let start = if *axis == Axis::Horizontal {
                    bounds.x
                } else {
                    bounds.y
                };
                let child_main_size = |child: &LayoutChild| match child.main {
                    Sizing::Fixed(value) => non_negative_finite(value),
                    Sizing::Content => match child.node {
                        LayoutNode::Leaf { size } => {
                            non_negative_finite(if *axis == Axis::Horizontal {
                                size.width
                            } else {
                                size.height
                            })
                        }
                        _ => 0.0,
                    },
                    Sizing::Fill => {
                        if valid_weight {
                            free / weight
                        } else {
                            0.0
                        }
                    }
                    Sizing::Flex(value) => {
                        let w = non_negative_finite(value);
                        if valid_weight && w > 0.0 {
                            let scaled = free * w / weight;
                            if scaled.is_finite() {
                                scaled
                            } else {
                                free * (w / weight)
                            }
                        } else {
                            0.0
                        }
                    }
                };
                let occupied = children.iter().map(&child_main_size).sum::<f32>() + gaps;
                let leftover = (main_extent - occupied).max(0.0);
                let extra_gap = match main {
                    Alignment::Center => 0.0,
                    Alignment::End => 0.0,
                    Alignment::SpaceBetween if children.len() > 1 => {
                        leftover / (children.len() - 1) as f32
                    }
                    Alignment::SpaceAround if !children.is_empty() => {
                        leftover / children.len() as f32
                    }
                    _ => 0.0,
                };
                let mut cursor = start
                    + match main {
                        Alignment::Center => leftover / 2.0,
                        Alignment::End => leftover,
                        Alignment::SpaceAround => extra_gap / 2.0,
                        _ => 0.0,
                    };
                let mut output = Vec::new();
                for child in children {
                    let child_main = child_main_size(child);
                    let child_cross = match child.cross {
                        Sizing::Fixed(value) => non_negative_finite(value).min(cross_extent),
                        _ => cross_extent,
                    };
                    let offset = if *cross == Alignment::Center {
                        (cross_extent - child_cross) / 2.0
                    } else if *cross == Alignment::End {
                        cross_extent - child_cross
                    } else {
                        0.0
                    };
                    let rect = if *axis == Axis::Horizontal {
                        Rect {
                            x: cursor,
                            y: bounds.y + offset,
                            width: child_main,
                            height: child_cross,
                        }
                    } else {
                        Rect {
                            x: bounds.x + offset,
                            y: cursor,
                            width: child_cross,
                            height: child_main,
                        }
                    };
                    output.extend(child.node.layout(rect));
                    cursor += child_main + gap + extra_gap;
                }
                output
            }
        }
    }
}
