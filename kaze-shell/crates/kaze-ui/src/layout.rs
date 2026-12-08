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
            Self::Padding { insets, child } => child.layout(Rect {
                x: bounds.x + insets.left,
                y: bounds.y + insets.top,
                width: (bounds.width - insets.left - insets.right).max(0.0),
                height: (bounds.height - insets.top - insets.bottom).max(0.0),
            }),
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
                let main_extent = if *axis == Axis::Horizontal {
                    bounds.width
                } else {
                    bounds.height
                };
                let cross_extent = if *axis == Axis::Horizontal {
                    bounds.height
                } else {
                    bounds.width
                };
                let gaps = *gap * children.len().saturating_sub(1) as f32;
                let fixed: f32 = children
                    .iter()
                    .map(|child| match child.main {
                        Sizing::Fixed(value) => value,
                        Sizing::Content => match child.node {
                            LayoutNode::Leaf { size } => {
                                if *axis == Axis::Horizontal {
                                    size.width
                                } else {
                                    size.height
                                }
                            }
                            _ => 0.0,
                        },
                        _ => 0.0,
                    })
                    .sum();
                let weight: f32 = children
                    .iter()
                    .map(|child| match child.main {
                        Sizing::Flex(weight) => weight.max(0.0),
                        Sizing::Fill => 1.0,
                        _ => 0.0,
                    })
                    .sum();
                let free = (main_extent - gaps - fixed).max(0.0);
                let start = if *axis == Axis::Horizontal {
                    bounds.x
                } else {
                    bounds.y
                };
                let occupied = children
                    .iter()
                    .map(|child| match child.main {
                        Sizing::Fixed(value) => value,
                        Sizing::Content => match child.node {
                            LayoutNode::Leaf { size } => {
                                if *axis == Axis::Horizontal {
                                    size.width
                                } else {
                                    size.height
                                }
                            }
                            _ => 0.0,
                        },
                        Sizing::Fill => {
                            if weight > 0.0 {
                                free / weight
                            } else {
                                0.0
                            }
                        }
                        Sizing::Flex(value) => {
                            if weight > 0.0 {
                                free * value.max(0.0) / weight
                            } else {
                                0.0
                            }
                        }
                    })
                    .sum::<f32>()
                    + gaps;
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
                    let child_main = match child.main {
                        Sizing::Fixed(value) => value,
                        Sizing::Content => match child.node {
                            LayoutNode::Leaf { size } => {
                                if *axis == Axis::Horizontal {
                                    size.width
                                } else {
                                    size.height
                                }
                            }
                            _ => 0.0,
                        },
                        Sizing::Fill => {
                            if weight > 0.0 {
                                free / weight
                            } else {
                                0.0
                            }
                        }
                        Sizing::Flex(value) => {
                            if weight > 0.0 {
                                free * value.max(0.0) / weight
                            } else {
                                0.0
                            }
                        }
                    };
                    let child_cross = match child.cross {
                        Sizing::Fixed(value) => value.min(cross_extent),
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
