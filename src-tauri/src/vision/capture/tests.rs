use super::*;

#[test]
fn only_shell_hidden_windows_may_provide_live_frames() {
    assert!(!shell_hidden(0).unwrap());
    assert!(shell_hidden(DWM_CLOAKED_SHELL).unwrap());
    for state in [1, 3, 4, 6, u32::MAX] {
        assert!(shell_hidden(state).is_err());
    }
}

#[test]
fn crop_uses_physical_client_offsets_on_a_secondary_monitor() {
    let target = Target {
        thread_id: 1,
        process_id: 1,
        shell_hidden: false,
        window: RECT {
            left: -915,
            top: 82,
            right: -101,
            bottom: 697,
        },
        frame: RECT {
            left: -908,
            top: 82,
            right: -108,
            bottom: 690,
        },
        client: RECT {
            left: -908,
            top: 110,
            right: -108,
            bottom: 690,
        },
    };
    let tight = target
        .client_crop(SizeInt32 {
            Width: 800,
            Height: 608,
        })
        .unwrap();
    assert_eq!(
        (tight.left, tight.top, tight.right, tight.bottom),
        (0, 28, 800, 608)
    );
    let full = target
        .client_crop(SizeInt32 {
            Width: 814,
            Height: 615,
        })
        .unwrap();
    assert_eq!(
        (full.left, full.top, full.right, full.bottom),
        (7, 28, 807, 608)
    );
    assert!(target
        .client_crop(SizeInt32 {
            Width: 800,
            Height: 607
        })
        .is_err());
}
