//! Split the approved vector without changing its paths, gradients or paint order.
pub const LIGHT: &str = include_str!("../assets/mascot/light.svg");
pub const NIGHT: &str = include_str!("../assets/mascot/night.svg");

use crate::mascot_motion::Pose;
use ameow_next::cat_appearance::CatAppearance;

pub fn classic_source(choice: CatAppearance, night: bool, corner: bool) -> &'static str {
    let pair = match choice {
        CatAppearance::AmeowBlue => [
            include_str!("../assets/mascot/blue-02-compact.svg"),
            include_str!("../assets/mascot/blue-02-corner.svg"),
        ],
        CatAppearance::Apricot => [
            include_str!("../assets/mascot/apricot-02-compact.svg"),
            include_str!("../assets/mascot/apricot-02-corner.svg"),
        ],
        _ if night => [
            include_str!("../assets/mascot/night-02-compact.svg"),
            include_str!("../assets/mascot/night-02-corner.svg"),
        ],
        _ => [
            include_str!("../assets/mascot/light-02-compact.svg"),
            include_str!("../assets/mascot/light-02-corner.svg"),
        ],
    };
    pair[usize::from(corner)]
}
pub fn is_crayon(choice: CatAppearance) -> bool {
    matches!(
        choice,
        CatAppearance::Milk | CatAppearance::Ginger | CatAppearance::Soot
    )
}

/// Deform control points above the ear's sloping root. The root and cheek stay fixed.
pub fn bend_point(x: f32, y: f32, right: bool, angle: f32) -> [f32; 2] {
    let u = if right { 60. - x } else { x };
    let crown = ((u - 15.) / 8.).clamp(0., 1.);
    let root = 30.7 - 7.5 * crown;
    let q = ((root - y).max(0.) / (root - 17.).max(1.)).min(1.);
    let weight = q * q * (3. - 2. * q);
    let (sin, cos) = (angle * weight).sin_cos();
    let cx = if right { 43. } else { 17. };
    [
        cx + (x - cx) * cos - (y - 28.) * sin,
        28. + (x - cx) * sin + (y - 28.) * cos,
    ]
}
fn bend_path(source: &str, right: bool, angle: f32) -> String {
    if angle == 0. {
        return source.to_owned();
    }
    let mut tokens = Vec::new();
    let bytes = source.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() {
            tokens.push(source[i..i + 1].to_owned());
            i += 1;
        } else if bytes[i].is_ascii_digit() || bytes[i] == b'-' || bytes[i] == b'.' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            tokens.push(source[start..i].to_owned());
        } else {
            i += 1;
        }
    }
    let mut out = String::new();
    let mut i = 0;
    while i < tokens.len() {
        if tokens[i].as_bytes()[0].is_ascii_alphabetic() {
            out.push_str(&tokens[i]);
            i += 1;
        } else {
            let x = tokens[i].parse::<f32>().expect("approved x");
            let y = tokens[i + 1].parse::<f32>().expect("approved y");
            let [x, y] = bend_point(x, y, right, angle);
            out.push_str(&format!("{x:.4} {y:.4} "));
            i += 2;
        }
    }
    out
}
fn bend_paths(group: &str, right: bool, angle: f32) -> String {
    let mut result = String::new();
    let mut rest = group;
    while let Some(at) = rest.find(" d=\"") {
        let start = at + 4;
        let end = start + rest[start..].find('"').expect("approved path");
        result.push_str(&rest[..start]);
        result.push_str(&bend_path(&rest[start..end], right, angle));
        rest = &rest[end..];
    }
    result.push_str(rest);
    result
}

pub fn rig_source(source: &str, p: Pose, night: bool) -> String {
    let mut svg = source.to_owned();
    for (i, side) in ["left", "right"].iter().enumerate() {
        let start = svg
            .find(&format!("<g id=\"ear-{side}\""))
            .expect("approved ear");
        let end = group_end(&svg, start);
        let bent = bend_paths(&svg[start..end], i == 1, p.ears[i]);
        svg.replace_range(start..end, &bent);
        // The white coat uses a separate outline mask. Bend the exact same path.
        let id = format!("<path id=\"stroke{}_5_277\"", i * 2);
        if let Some(start) = svg.find(&id) {
            let end = start + svg[start..].find("/>").unwrap() + 2;
            let bent = bend_paths(&svg[start..end], i == 1, p.ears[i]);
            svg.replace_range(start..end, &bent);
        }
        let closed = if p.sleepy {
            let t = ((p.blink - 0.69) / 0.25).clamp(0., 1.);
            t * t * (3. - 2. * t)
        } else {
            0.
        };
        svg=svg.replace(&format!("id=\"eye-{side}\" transform=\"translate(0 33.3) scale(1 1) translate(0 -33.3)\""),&format!("id=\"eye-{side}\" opacity=\"{}\" transform=\"translate(0 33.3) scale(1 {}) translate(0 -33.3)\"",1.-closed,1.-0.925*p.blink));
        svg = svg.replace(
            &format!("id=\"gaze-{side}\" transform=\"translate(0 0)\""),
            &format!(
                "id=\"gaze-{side}\" transform=\"translate({} {})\"",
                p.gaze[0], p.gaze[1]
            ),
        );
        svg = svg.replace(
            &format!("id=\"glint-{side}\" opacity=\"1\""),
            &format!("id=\"glint-{side}\" opacity=\"{}\"", (1. - p.blink).powi(2)),
        );
        if closed > 0. {
            let head = svg.find("<g id=\"head\"").unwrap();
            let end = group_end(&svg, head) - 4;
            let x = if i == 0 { 17.85 } else { 35.65 };
            svg.insert_str(end,&format!(r##"<path d="M{x} 32.9 q3.15 1.7 6.3 0" fill="none" stroke="{}" stroke-linecap="round" stroke-width="0.95" opacity="{closed}"/>"##,if night {"#242526"} else {"#d9dee7"}));
        }
        let up = p.grip[i];
        let w = p.load[i];
        let n = if i == 0 { 11. } else { 49. };
        let sign = if i == 0 { -1. } else { 1. };
        svg=svg.replace(&format!("id=\"paw{i}\""),&format!("id=\"paw{i}\" transform=\"translate({} {}) rotate({}) scale({} {}) translate({} -40)\"",n-sign*up*0.95,40.-2.*up+0.36*w,sign*up*8.,1.+0.105*w-0.06*up,1.-0.125*w+0.09*up,-n));
    }
    svg = svg.replace(
        "id=\"head\" transform=\"translate(0 0)\"",
        &format!(
            "id=\"head\" transform=\"translate({} {}) rotate({} 30 40)\"",
            p.head[0],
            p.head[1],
            p.head_tilt.to_degrees()
        ),
    );
    svg
}

#[cfg(test)]
mod rig_tests {
    use super::*;
    #[test]
    fn ear_roots_are_fixed_and_tips_bend_in_both_directions() {
        for right in [false, true] {
            for angle in [-0.26, 0.26] {
                let x = if right { 48. } else { 12. };
                assert_eq!(bend_point(x, 34., right, angle), [x, 34.]);
                let x = if right { 46. } else { 14. };
                assert_ne!(bend_point(x, 17., right, angle), [x, 17.]);
            }
        }
    }
    #[test]
    fn all_classic_coats_share_the_rig_and_paw_transforms() {
        for choice in [
            CatAppearance::Classic,
            CatAppearance::AmeowBlue,
            CatAppearance::Apricot,
        ] {
            for night in [false, true] {
                let source = classic_source(choice, night, false);
                let p = Pose {
                    ears: [0.2, -0.2],
                    grip: [1., 0.],
                    load: [0., 1.],
                    ..Pose::default()
                };
                let svg = rig_source(source, p, night);
                assert!(svg.contains("49.8"));
                assert!(svg.contains("id=\"paw0\" transform="));
                assert!(svg.contains("id=\"ear-left\" transform=\"rotate(0 17 28)\""));
                assert_ne!(svg, source);
                assert!(!svg.contains("NaN"));
            }
        }
    }
}

pub struct Parts<'a> {
    pub head: &'a str,
    pub perch: &'a str,
    pub paws: &'a str,
    pub defs: String,
}
impl<'a> Parts<'a> {
    pub fn new(source: &'a str) -> Self {
        let head = source.find(r#"<g id="head""#).expect("approved head");
        let perch = source.find(r#"<g id="perch-a""#).expect("approved perch");
        let end = source.rfind("</g>").expect("approved root clip group");
        let defs = source
            .match_indices("<defs>")
            .map(|(start, _)| {
                let end = start
                    + source[start..]
                        .find("</defs>")
                        .expect("approved definitions")
                    + 7;
                &source[start..end]
            })
            .collect::<String>();
        assert!(!defs.is_empty(), "approved definitions");
        Self {
            head: &source[head..group_end(source, head)],
            perch: &source[perch..group_end(source, perch)],
            paws: &source[group_end(source, perch)..end],
            defs,
        }
    }
    pub fn document(&self, body: &str) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="60" height="60" viewBox="0 0 60 60" fill="none">{}{body}</svg>"#,
            self.defs
        )
    }
}
pub(crate) fn group_end(source: &str, start: usize) -> usize {
    let mut depth = 0;
    for (offset, _) in source[start..].match_indices('<') {
        let at = start + offset;
        if source[at..].starts_with("<g ") || source[at..].starts_with("<g>") {
            depth += 1;
        } else if source[at..].starts_with("</g>") {
            depth -= 1;
            if depth == 0 {
                return at + 4;
            }
        }
    }
    panic!("embedded vector group must close")
}

/// Offline authored preview only. Production translates cached layers in its shared carrier.
#[cfg(test)]
pub fn composed(source: &str, scene: crate::mascot_reveal::Scene) -> String {
    let p = Parts::new(source);
    let clip = if source == NIGHT {
        "clip0_5_277"
    } else {
        "clip0_5_276"
    };
    let paws = if scene.paws_y >= 8. {
        String::new()
    } else if scene.paws_y == 0. && scene.perch_y == 0. {
        p.paws.to_owned()
    } else {
        format!(
            r#"<g clip-path="url(#reveal-paws)"><g transform="translate(0 {})">{}</g></g>"#,
            scene.perch_y + scene.paws_y,
            p.paws
        )
    };
    let body = format!(
        r#"<defs><clipPath id="reveal-paws"><rect width="60" height="{}"/></clipPath></defs><g clip-path="url(#{clip})"><g opacity="{}" transform="translate(0 {})">{}</g><g transform="translate(0 {})">{}</g>{paws}</g>"#,
        41. + scene.perch_y,
        scene.head_alpha,
        scene.head_y,
        p.head,
        scene.perch_y,
        p.perch
    );
    p.document(&body)
}
