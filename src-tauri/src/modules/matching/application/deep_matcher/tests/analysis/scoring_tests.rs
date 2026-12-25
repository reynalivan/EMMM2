use super::*;

// Covers: TC-2.2-Task10-01
#[test]
fn test_score_clamped_reason_capped_and_evidence_capped_deterministically() {
    let mut state = ScoreState::new();

    apply_hash_contribution(&mut state, 1, 1, 90.0);
    apply_alias_contribution(&mut state, "alias-hit", 30.0);
    apply_token_overlap_contribution(&mut state, 1.0, 25.0);

    let deep_tokens: Vec<String> = (0..20).map(|idx| format!("deep{idx:02}")).collect();
    apply_deep_token_contribution(&mut state, &deep_tokens, 1.0, 20.0, 1.0, 8.0);

    assert_eq!(state.score, 100.0);
    assert_eq!(state.reasons.len(), MAX_REASONS_PER_CANDIDATE);
    assert!(matches!(state.reasons[0], Reason::HashOverlap { .. }));
    assert!(state
        .reasons
        .iter()
        .any(|reason| matches!(reason, Reason::AliasStrict { .. })));

    let mut evidence = Evidence {
        matched_hashes: (0..80).rev().map(|idx| format!("{idx:08x}")).collect(),
        matched_tokens: (0..80).rev().map(|idx| format!("token{idx:02}")).collect(),
        matched_sections: (0..80)
            .rev()
            .map(|idx| format!("section{idx:02}"))
            .collect(),
        scanned_ini_files: 0,
        scanned_name_items: 0,
    };

    cap_evidence(&mut evidence);

    assert_eq!(evidence.matched_hashes.len(), MAX_EVIDENCE_HASHES);
    assert_eq!(evidence.matched_tokens.len(), MAX_EVIDENCE_TOKENS);
    assert_eq!(evidence.matched_sections.len(), MAX_EVIDENCE_SECTIONS);
    assert_eq!(evidence.matched_hashes[0], "00000000");
    assert_eq!(evidence.matched_tokens[0], "token00");
    assert_eq!(evidence.matched_sections[0], "section00");
}

// Covers: TC-2.2-Task10-02
#[test]
fn test_direct_name_support_only_is_not_primary_evidence() {
    let mut state = ScoreState::new();
    let name_tokens = vec!["raiden".to_string(), "shogun".to_string()];
    let tag_tokens = vec!["electro".to_string()];

    apply_direct_name_support_contribution(
        &mut state,
        &name_tokens,
        &tag_tokens,
        4.0,
        2.0,
        10.0,
        6.0,
    );

    assert!(state
        .reasons
        .iter()
        .all(|reason| matches!(reason, Reason::DirectNameSupport { .. })));
    assert!(!has_primary_evidence(&state.reasons));
}

/// Benchmarks EMMM2's uniform log-df hash delta against mod_dini's role-weighted
/// heuristic (IB=3, PositionVB=3, BlendVB=2, TexcoordVB=2, DrawVB=1, Texture=0.5 / owners).
#[test]
fn benchmark_uniform_log_df_vs_role_weighted_hash_signal() {
    let emmm_delta = |df: usize| -> f32 {
        let w = 1.0_f32 / ((df as f32) + 1.8).ln();
        (3.0 * w) + if df == 1 { 9.0 } else { 0.0 }
    };
    let dini_delta =
        |role_weight: f32, owners: usize| -> f32 { role_weight / (owners.max(1) as f32) };

    // Case 1: Unique IB hash (df=1) vs unique Texture hash (df=1).
    let emmm_unique_ib = emmm_delta(1);
    let emmm_unique_tex = emmm_delta(1);
    let dini_unique_ib = dini_delta(3.0, 1);
    let dini_unique_tex = dini_delta(0.5, 1);

    // EMMM2 treats unique IB and unique Texture identically; mod_dini separates them 6:1.
    assert!((emmm_unique_ib - emmm_unique_tex).abs() < f32::EPSILON);
    assert!((dini_unique_ib / dini_unique_tex - 6.0).abs() < 0.001);

    // Case 2: Shared texture hash (df=4) vs unique PositionVB (df=1).
    let emmm_shared_tex = emmm_delta(4);
    let dini_shared_tex = dini_delta(0.5, 4);
    assert!(emmm_unique_ib > emmm_shared_tex * 6.0);
    assert!(dini_unique_ib > dini_shared_tex * 20.0);
    // Role-weighted separation is markedly steeper when a texture collides across characters.
    assert!(dini_unique_ib / dini_shared_tex > emmm_unique_ib / emmm_shared_tex);
}
