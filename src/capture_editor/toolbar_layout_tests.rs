use super::{property_bounds, toolbar_size};

#[test]
fn full_toolbar_keeps_its_size_when_selection_changes() {
    for width in [304., 504., 784., 1200.] {
        for pinned in [false, true] {
            let tool = Some(if pinned { 56. } else { 76. });
            let size = toolbar_size(width, tool, pinned, false);
            assert_eq!(size, toolbar_size(width, tool, pinned, true));
            assert!(size[0] <= width);
        }
    }
}

#[test]
fn narrow_toolbar_wraps_and_property_panel_stays_inside_viewport() {
    assert!(
        toolbar_size(304., Some(76.), false, false)[1]
            > toolbar_size(1200., Some(76.), false, false)[1]
    );
    for viewport in [[320., 180.], [800., 600.]] {
        for anchor in [[0., 0.], [viewport[0] - 1., viewport[1] - 1.]] {
            let [x, y, width, height] = property_bounds(anchor, viewport);
            assert!(x >= 8. && y >= 8.);
            assert!(x + width <= viewport[0] - 8.);
            assert!(y + height <= viewport[1] - 8.);
        }
    }
}
