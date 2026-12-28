//! Slice 38b: an Asset placed inside another asset becomes a Group.
//!
//! `mw.asset("stall", barrel_asset)`, `mw.group("x", barrel_asset)` and
//! `barrel_asset.group("barrel_left")` turn the built asset into a Group named after the asset (or
//! the given name). Every name inside it (parts, groups, sockets, colliders) gets the group's name
//! and `_` as a prefix, so two copies never collide. Its colliders come along as collider nodes, and
//! its allowances and named expectations come along with prefixed part names. Asset-level settings
//! (style, look, palette, budget, collision mode, clips) yield to the outer asset; colours and
//! materials live on the parts and travel with them.

use crate::expect::{AllowanceSpec, ExpectRef, ExpectationSpec};
use crate::scene::{Asset, Group, SceneNode};

/// The group made from an asset, with what the outer asset should take over.
#[derive(Debug, Clone)]
pub struct Nested {
    pub group: Group,
    pub allowances: Vec<AllowanceSpec>,
    pub expectations: Vec<ExpectationSpec>,
    /// Every name inside the group (parts, groups, sockets, colliders), after the prefix.
    pub names: Vec<String>,
    /// How many clips the asset had (they do not come along).
    pub dropped_clips: usize,
}

/// `prefix_name`: the name an inner node gets.
pub fn prefixed(prefix: &str, name: &str) -> String {
    format!("{prefix}_{name}")
}

fn rename(node: &SceneNode, prefix: &str, names: &mut Vec<String>) -> SceneNode {
    match node {
        SceneNode::Part(p) => {
            let mut q = p.clone();
            let own = p.name.clone().unwrap_or_else(|| p.kind.prefix().to_string());
            let n = prefixed(prefix, &own);
            names.push(n.clone());
            q.name = Some(n);
            SceneNode::Part(q)
        }
        SceneNode::Group(g) => {
            let mut q = g.clone();
            q.name = prefixed(prefix, &g.name);
            names.push(q.name.clone());
            q.children = g.children.iter().map(|c| rename(c, prefix, names)).collect();
            SceneNode::Group(q)
        }
        SceneNode::Socket(s) => {
            let mut q = s.clone();
            q.name = prefixed(prefix, &s.name);
            names.push(q.name.clone());
            SceneNode::Socket(q)
        }
        SceneNode::Collider(c) => {
            let mut q = c.clone();
            if let Some(ref n) = c.name {
                let pn = prefixed(prefix, n);
                names.push(pn.clone());
                q.name = Some(pn);
            }
            SceneNode::Collider(q)
        }
        SceneNode::Skeleton(sk) => SceneNode::Skeleton(sk.clone()),
    }
}

fn rename_ref(r: &ExpectRef, prefix: &str) -> Option<ExpectRef> {
    let n = r.explicit_name.as_ref()?;
    let mut q = r.clone();
    q.explicit_name = Some(prefixed(prefix, n));
    q.label = prefixed(prefix, &r.label);
    Some(q)
}

fn rename_expectation(e: &ExpectationSpec, prefix: &str) -> Option<ExpectationSpec> {
    Some(match e {
        ExpectationSpec::Contact { a, b, max_gap_m } => ExpectationSpec::Contact {
            a: rename_ref(a, prefix)?,
            b: rename_ref(b, prefix)?,
            max_gap_m: *max_gap_m,
        },
        ExpectationSpec::Gap { a, b, axis, min_gap_m, max_gap_m } => ExpectationSpec::Gap {
            a: rename_ref(a, prefix)?,
            b: rename_ref(b, prefix)?,
            axis: *axis,
            min_gap_m: *min_gap_m,
            max_gap_m: *max_gap_m,
        },
        ExpectationSpec::Within { inner, outer, margin_m } => ExpectationSpec::Within {
            inner: rename_ref(inner, prefix)?,
            outer: rename_ref(outer, prefix)?,
            margin_m: *margin_m,
        },
    })
}

/// The asset as a Group named `name`, every inner name prefixed with `name_`.
pub fn asset_as_group(asset: &Asset, name: &str) -> Result<Nested, String> {
    crate::scene::validate_name("name", name)?;
    if !asset.skeletons.is_empty() {
        return Err(format!(
            "asset {:?} has a skeleton and cannot go inside another asset; build the creature as its own asset, \
             or use lib.mesh(\"{}\") for one still mesh",
            asset.name, asset.name
        ));
    }
    let mut names = Vec::new();
    let mut children: Vec<SceneNode> =
        asset.children.iter().map(|c| rename(c, name, &mut names)).collect();
    for col in &asset.manual_colliders {
        children.push(rename(&SceneNode::Collider(col.clone()), name, &mut names));
    }
    let group = Group::new(name.to_string(), children)?;
    let allowances = asset
        .allowances
        .iter()
        .map(|a| {
            let mut q = a.clone();
            q.parts = if a.parts.is_empty() {
                // A whole-asset allowance covers only this asset's own pieces.
                let mut all = vec![name.to_string()];
                all.extend(names.iter().cloned());
                all
            } else {
                a.parts
                    .iter()
                    .filter(|p| !p.starts_with("clip:"))
                    .map(|p| prefixed(name, p))
                    .collect()
            };
            q
        })
        .filter(|a| !a.parts.is_empty())
        .collect();
    let expectations = asset
        .expectations
        .iter()
        .filter_map(|e| rename_expectation(e, name))
        .collect();
    Ok(Nested { group, allowances, expectations, names, dropped_clips: asset.clips.len() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Color;
    use crate::scene::{Part, Socket};

    fn small_asset() -> Asset {
        let c = Color::parse("#806040").unwrap();
        let body = Part::new_box(0.4, 0.6, 0.4, c.clone(), None, Some("body".into())).unwrap();
        let lid = Part::new_box(0.4, 0.05, 0.4, c, None, Some("lid".into())).unwrap();
        let top = Group::new("top".into(), vec![SceneNode::Part(lid)]).unwrap();
        let s = Socket::new("tap".into(), crate::math::Vec3::new(0.0, 0.3, 0.2), crate::math::Direction::Front)
            .unwrap();
        Asset::new(
            "barrel".into(),
            vec![SceneNode::Part(body), SceneNode::Group(top), SceneNode::Socket(s)],
            Some(500),
            None,
        )
        .unwrap()
    }

    #[test]
    fn names_get_the_group_prefix() {
        let n = asset_as_group(&small_asset(), "barrel_left").unwrap();
        assert_eq!(n.group.name, "barrel_left");
        assert_eq!(n.names, vec!["barrel_left_body", "barrel_left_top", "barrel_left_lid", "barrel_left_tap"]);
    }

    #[test]
    fn two_copies_fit_in_one_asset() {
        let a = small_asset();
        let l = asset_as_group(&a, "left").unwrap().group;
        let r = asset_as_group(&a, "right").unwrap().group;
        let outer = Asset::new("stall".into(), vec![SceneNode::Group(l), SceneNode::Group(r)], None, None);
        assert!(outer.is_ok(), "{outer:?}");
    }

    #[test]
    fn whole_asset_allowance_covers_only_its_pieces() {
        let a = small_asset()
            .with_allowances(vec![AllowanceSpec::new("floating_parts", vec![], "lid sits loose").unwrap()]);
        let n = asset_as_group(&a, "b").unwrap();
        assert_eq!(n.allowances.len(), 1);
        assert!(n.allowances[0].parts.contains(&"b_lid".to_string()));
        assert!(n.allowances[0].parts.contains(&"b".to_string()));
    }
}
