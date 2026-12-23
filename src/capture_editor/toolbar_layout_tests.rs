use super::{property_span, toolbar_size};

#[test]
fn pin_toolbar_keeps_its_size_when_selection_changes() {
    for width in [304., 504., 784., 1200.] {
        let size = toolbar_size(width, Some(56.), true, false);
        assert_eq!(size, toolbar_size(width, Some(56.), true, true));
        assert!(size[0] <= width);
    }
}

#[test]
fn narrow_toolbar_wraps_and_property_panel_stays_inside_viewport() {
    assert!(
        toolbar_size(304., Some(56.), true, false)[1]
            > toolbar_size(1200., Some(56.), true, false)[1]
    );
    for viewport in [180., 320., 800.] {
        for anchor in [0., viewport - 1.] {
            let (x, width) = property_span(anchor, viewport);
            assert!(x >= 8. && x + width <= viewport - 8.);
        }
    }
}
