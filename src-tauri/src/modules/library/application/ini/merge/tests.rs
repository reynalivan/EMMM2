use super::apply::apply_merge_plan;
use super::model::MergeFileInput;
use super::plan::build_merge_plan;
use super::verify::{inspect_mod_ini_invariants, verify_merge_plan};

#[test]
fn merges_colliding_sections_and_globals_while_preserving_present() {
    let inputs = vec![
        MergeFileInput {
            rel_path: "a.ini".to_string(),
            text: "[Constants]\nglobal $mode = 0\n\n[Present]\npost $mode = 0\n\n[TextureOverrideBody]\nhash = 11111111\nrun = CommandListDraw\n\n[CommandListDraw]\nif $mode == 0\n  draw = 4, 0\nendif\n".to_string(),
        },
        MergeFileInput {
            rel_path: "sub/b.ini".to_string(),
            text: "[Constants]\nglobal $mode = 1\n\n[Present]\npost $mode = 1\n\n[TextureOverrideBody]\nhash = 22222222\nfilename = tex/body.dds\n\n[PoolCache]\npool_size = 4\n".to_string(),
        },
    ];

    let plan = build_merge_plan(&inputs, "merged.ini").expect("plan succeeds");
    assert_eq!(plan.section_collisions, 1);
    assert_eq!(plan.variable_collisions, 1);

    let applied = apply_merge_plan(&plan);
    assert!(applied.text.contains("[TextureOverrideBody_sub_b]"));
    assert!(applied.text.contains("$mode_sub_b"));
    assert!(applied.text.contains("sub\\tex\\body.dds"));
    assert!(applied.text.contains("[PoolCache]"));

    let invariants = verify_merge_plan(&plan, &applied, |_| true);
    assert!(
        invariants.iter().all(|i| i.ok),
        "expected all invariants ok, got: {invariants:?}"
    );
}

#[test]
fn v10_blocks_local_var_collision_with_renamed_global() {
    let inputs = vec![
        MergeFileInput {
            rel_path: "a.ini".to_string(),
            text: "[Constants]\nglobal $temp = 0\n".to_string(),
        },
        MergeFileInput {
            rel_path: "b.ini".to_string(),
            text: "[Constants]\nglobal $temp = 1\n\n[CommandListTest]\nlocal $temp = 2\nif $temp == 2\n  draw = 4, 0\nendif\n".to_string(),
        },
    ];

    let plan = build_merge_plan(&inputs, "merged.ini").expect("plan succeeds");
    let applied = apply_merge_plan(&plan);
    let invariants = verify_merge_plan(&plan, &applied, |_| true);
    let v10 = invariants
        .iter()
        .find(|i| i.code == "V10")
        .expect("v10 present");
    assert!(
        !v10.ok,
        "V10 must fail when local $temp collides with renamed global"
    );
}

#[test]
fn v11_detects_mutual_include_in_mod_health_and_merge() {
    let inputs = vec![
        MergeFileInput {
            rel_path: "a.ini".to_string(),
            text: "[IncludeSub]\ninclude = b.ini\n".to_string(),
        },
        MergeFileInput {
            rel_path: "b.ini".to_string(),
            text: "[TextureOverrideHead]\nhash = 33333333\n".to_string(),
        },
    ];

    let findings = inspect_mod_ini_invariants(&inputs);
    assert!(
        findings.iter().any(|f| f.code == "MUTUAL_INCLUDE_CYCLE"),
        "expected MUTUAL_INCLUDE_CYCLE finding, got: {findings:?}"
    );

    let plan = build_merge_plan(&inputs, "merged.ini").expect("plan succeeds");
    let applied = apply_merge_plan(&plan);
    let invariants = verify_merge_plan(&plan, &applied, |_| true);
    let v11 = invariants
        .iter()
        .find(|i| i.code == "V11")
        .expect("v11 present");
    assert!(!v11.ok, "V11 must fail when a.ini includes sibling b.ini");
}
