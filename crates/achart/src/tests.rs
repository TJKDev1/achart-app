use super::{ICON, ICON_SIZE, window_icon};

#[test]
fn the_icon_is_square_rgba_of_its_size() {
    let pixels = usize::try_from(ICON_SIZE * ICON_SIZE).unwrap();
    assert_eq!(ICON.len(), pixels * 4, "four bytes a pixel");
    assert!(window_icon().is_ok(), "the system makes an icon of it");
}
