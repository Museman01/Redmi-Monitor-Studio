use redmi_wire_core::{
    display_catalog::{hdr_state, project, Domain, Field::*, Observation, State},
    picture::Capability,
};

fn cap(min: i32, max: i32, step: u32, writable: bool) -> Capability {
    Capability { min, max, step, writable }
}

#[test]
fn upstream_modes_order_and_hidden_current_scene() {
    let caps = [(PictureMode, cap(0, 44, 1, true)), (HdrToneMapping, cap(0, 3, 1, true))].into();
    let snapshot = [(PictureMode, 11), (HdrToneMapping, 0)].into();
    for (signal, expected) in [(None, vec![22, 17, 15]), (Some(false), vec![2, 3, 4])] {
        let projection = project(&caps, &snapshot, signal);
        let State::Available { domain: Domain::Choices(options), observation, .. } = &projection[0].1 else {
            panic!("picture mode missing");
        };
        assert_eq!(options.iter().map(|o| o.value).collect::<Vec<_>>(), expected);
        assert_eq!(*observation, Observation::Observed {
            value: 11, label: Some("杜比视界明亮"), in_domain: false,
        });
        assert_eq!(matches!(projection[5].1, State::Inactive), signal == Some(false));
    }
    assert_eq!(hdr_state(Some(true), Some(2)), Some(true));
    assert_eq!(hdr_state(None, Some(2)), Some(false));
    assert_eq!(hdr_state(None, Some(44)), None);
    assert_eq!(hdr_state(None, None), None);
}

#[test]
fn negotiates_gapped_options_and_stepped_gain_without_guessing() {
    let caps = [
        (LocalDimming, cap(0, 3, 2, false)), (ColorTemp, cap(0, 8, 1, true)),
        (RedGain, cap(520, 1530, 10, true)), (Gamut, cap(3, 7, 2, true)),
        (ResponseTime, cap(100, 200, 1, true)),
    ].into();
    let snapshot = [(LocalDimming, 3), (ColorTemp, 3), (RedGain, 1524)].into();
    let projection = project(&caps, &snapshot, None).into_iter().collect::<std::collections::BTreeMap<_,_>>();
    for (field, expected) in [(LocalDimming, vec![0, 2]), (Gamut, vec![3, 5, 7]), (ColorTemp, vec![0, 1, 2, 8, 3])] {
        let State::Available { domain: Domain::Choices(options), advertised_writable, .. } = &projection[&field] else {
            panic!("missing catalog");
        };
        assert_eq!(options.iter().map(|o| o.value).collect::<Vec<_>>(), expected);
        assert_eq!(*advertised_writable, field != LocalDimming);
    }
    assert_eq!(projection[&RedGain], State::Available {
        domain: Domain::Slider(cap(530, 1520, 10, true)),
        observation: Observation::Observed { value: 1524, label: None, in_domain: false },
        advertised_writable: true,
    });
    assert_eq!(projection[&ResponseTime], State::NoCompatibleDomain);
    assert_eq!(projection[&BlueGain], State::Unsupported);
}

#[test]
fn missing_known_inactive_and_unsupported_stay_distinct() {
    let caps = [(RedGain, cap(524, 1524, 1, true)), (LocalDimming, cap(0, 3, 1, true)), (ColorTemp, cap(0, 8, 1, true))].into();
    for (color, expected) in [(None, State::DependencyUnknown), (Some(1), State::Inactive)] {
        let snapshot = color.into_iter().map(|v| (ColorTemp, v)).collect();
        let rows = project(&caps, &snapshot, None).into_iter().collect::<std::collections::BTreeMap<_,_>>();
        assert_eq!(rows[&RedGain], expected);
        assert_eq!(rows[&PictureMode], State::Unsupported);
        assert!(matches!(rows[&LocalDimming], State::Available { observation: Observation::Missing, .. }));
    }
}

#[test]
fn swift_catalog_fixture_matches_public_projection() {
    // ControlOptionCatalog.swift at 6786a876…, blob a50a2627… .
    let expected: &[(redmi_wire_core::display_catalog::Field, &[(i32, &str)])] = &[
        (PictureMode, &[(22, "HDR 标准"), (17, "HDR 电影"), (15, "HDR 游戏")]),
        (LocalDimming, &[(0, "关"), (1, "低"), (2, "中"), (3, "高")]),
        (HdrToneMapping, &[(0, "HGiG"), (1, "层次"), (2, "动态"), (3, "明亮")]),
        (ColorTemp, &[(0, "冷色"), (1, "标准"), (2, "暖色"), (8, "原色"), (3, "自定义")]),
        (Gamut, &[(0, "自动"), (3, "sRGB"), (6, "DCI-P3"), (4, "AdobeRGB"), (5, "BT2020"), (7, "BT709")]),
        (DynamicDefinition, &[(0, "关"), (1, "低"), (2, "中"), (3, "高")]),
        (ResponseTime, &[(1, "普通"), (2, "快速"), (3, "高速")]),
    ];
    let capabilities = expected.iter().map(|(field, _)| (*field, cap(0, 44, 1, false))).collect();
    let rows = project(&capabilities, &Default::default(), Some(true)).into_iter().collect::<std::collections::BTreeMap<_,_>>();
    for (field, options) in expected {
        let State::Available { domain: Domain::Choices(actual), .. } = &rows[field] else { panic!("not projected"); };
        assert_eq!(actual.iter().map(|item| (item.value, item.label)).collect::<Vec<_>>(), *options);
    }
}

#[test]
fn contradictory_unknown_and_unavailable_parent_readbacks_do_not_enable_dependents() {
    use std::collections::BTreeMap;
    let base = [(RedGain, cap(524, 1524, 1, true)), (HdrToneMapping, cap(0, 3, 1, true))];
    for (color_cap, observed_color, expected) in [
        (Some(cap(0, 8, 2, true)), Some(3), State::DependencyUnknown),
        (Some(cap(0, 8, 0, true)), Some(3), State::DependencyUnknown),
        (Some(cap(0, 999, 1, true)), Some(999), State::DependencyUnknown),
        (Some(cap(0, 8, 1, true)), Some(4), State::Inactive),
        (Some(cap(0, 8, 1, true)), Some(5), State::Inactive),
        (None, Some(3), State::DependencyUnknown),
        (Some(cap(0, 8, 1, true)), None, State::DependencyUnknown), // stale reading omitted
    ] {
        let mut capabilities = BTreeMap::from(base);
        if let Some(parent) = color_cap { capabilities.insert(ColorTemp, parent); }
        let snapshot = observed_color.into_iter().map(|value| (ColorTemp, value)).collect();
        let rows = project(&capabilities, &snapshot, None).into_iter().collect::<BTreeMap<_, _>>();
        assert_eq!(rows[&RedGain], expected);
    }

    let mut capabilities = BTreeMap::from(base);
    capabilities.insert(PictureMode, cap(2, 4, 1, true));
    let snapshot = [(PictureMode, 11)].into();
    let rows = |signal| project(&capabilities, &snapshot, signal).into_iter().collect::<BTreeMap<_, _>>();
    assert_eq!(rows(None)[&HdrToneMapping], State::DependencyUnknown);
    assert_eq!(rows(Some(false))[&HdrToneMapping], State::Inactive);
    assert!(matches!(rows(Some(true))[&HdrToneMapping], State::Available { .. }));
    assert!(matches!(rows(Some(false))[&PictureMode], State::Available {
        observation: Observation::Observed {
            label: Some("杜比视界明亮"), in_domain: false, ..
        }, ..
    }));

    capabilities.remove(&PictureMode);
    let rows = project(&capabilities, &snapshot, None).into_iter().collect::<BTreeMap<_, _>>();
    assert_eq!(rows[&HdrToneMapping], State::DependencyUnknown);
}
