# Spec coverage

Which tests check each rule in `docs/spec.md`. Rust tests are `file::test` under
`crates/fluxo-web/tests/` (unit tests: `crates/fluxo-web/src/<module>.rs`); browser tests are named
by their title in `tests/browser/flows.spec.mjs` and run in Chromium (with and without JavaScript)
and Firefox. Keep this table in step with the spec: a rule with no test here is a gap.

| Rule | Tests |
|---|---|
| G1 | spec::g1_security_headers · browser "pages send a strict content security policy…" |
| G2 | the whole browser suite in the no-JavaScript project |
| G3 | spec::g3_every_action_needs_the_form_token |
| G4 | spec::g4_g7_not_found_reveals_nothing · launch::unknown_pages_get_a_proper_404 |
| G5 | spec::g5_server_errors_say_nothing_more |
| G6 | spec::g6_health_says_nothing_else · launch::health_check_answers_even_before_setup |
| G7 | spec::g4_g7_not_found_reveals_nothing · signin::static_files_are_served · offline::g7_only_the_named_static_files_are_served |
| G8 | spec::g8_v2_s3_what_each_kind_of_person_sees · collaboration::invite_accept_and_contribute (badge) · browser "on phones, Focus, Goals and Teams float at the bottom right (G8)" |
| G9 | accounts::settings_save_and_validate · spec::g9_g16_… · browser "theme is saved to the account" |
| G10 | security::g10_user_text_is_escaped_everywhere_it_shows |
| G11 | browser "keyboard shortcuts go to real pages (G11)" (g f, g g, g t, g s) |
| G12 | spec::g8_v2_s3_what_each_kind_of_person_sees |
| G13 | spec::g13_control_and_bidi_characters_are_removed_from_text |
| G14 | spec::g14_picker_labels_show_at_most_two_goals_above |
| G15 | browser "every page meets WCAG 2.1 AA in light and dark (G15)" |
| G16 | spec::g9_g16_pages_are_light_and_sign_in_uses_the_system_theme |
| G17 | browser "every page fits a phone screen (G17)" |
| G18 | spec::g18_every_page_ends_with_the_source_footer |
| G19 | offline::g19_pages_can_be_installed · offline::g19_the_session_cookie_lasts_30_days_and_renews_while_used |
| G20 | offline::g20_the_offline_list_is_the_persons_own_readable_pages · offline::g20_the_service_worker_and_offline_page_are_served_before_setup_too · browser "pages stay readable offline, read-only, and leave with the person (G20)" (Chromium with JavaScript: Playwright runs service workers only there) |
| PF1 | spec::pf1_a_very_deep_tree_stays_cheap_for_everyone · access::deep_trees_take_one_pass · access::one_pass_access_matches_the_rules |
| PF2 | spec::pf2_malformed_requests_are_refused_without_errors · spec::go6_a_malformed_parent_creates_nothing |
| F1–F3, F5 | spec::f1_f2_a_fresh_instance_needs_the_setup_link · accounts::first_person_sets_up_the_instance_as_administrator |
| F4 | accounts::first_person_sets_up_… · spec::f4_only_one_first_account_even_when_two_race |
| V1 | spec::v1_signed_out_visitors_are_sent_to_sign_in · spec::v1_signed_out_pages_link_back_to_sign_in_the_same_way |
| V2 | spec::g8_v2_s3_… · signin::password_then_code_then_focus |
| V3 | signin::password_then_code_then_focus (same answer either way) · spec::v3_a_wrong_password_keeps_the_username. The equal timing is by construction (a dummy hash for unknown names), not timed in tests. |
| V4 | security::v4_* · security::changing_the_case_of_a_username_does_not_dodge_the_limit · launch::repeated_wrong_passwords_are_slowed_down · throttle::addresses_are_bucketed |
| V5 | signin::password_then_code_then_focus · signin::without_2fa_password_signs_straight_in · teams::t15_a_signed_out_invitee_comes_back_to_the_link · teams::v5_tm11_the_return_waits_for_the_second_factor |
| V6 | security::v6_session_ids_change_at_sign_in_and_old_ones_die |
| V7 | accounts::sign_up_follows_the_administrators_choice · accounts::open_sign_up_makes_at_most_five_accounts_an_hour_from_one_address · username::* · spec::d4_a_deleted_account_keeps_its_username |
| V8 | accounts::sign_up_follows_the_administrators_choice · browser "an invitation link brings in one new person" |
| V9 | accounts::administrator_code_gets_a_locked_out_person_back_in · spec::v9_… · browser "a locked-out person gets back in…" |
| V10 | signin::password_then_code_then_focus |
| H1 | signin::password_then_code_then_focus (replay) · spec::h1_codes_from_the_neighbouring_steps_work_and_older_ones_do_not |
| H2 | accounts::turning_on_2fa_gives_recovery_codes_that_work_once · browser "a recovery code signs in once" |
| H3 | signin::five_wrong_codes_end_the_attempt |
| H4 | signin::password_then_code_then_focus · spec::se1_idle_sessions_are_purged |
| R1, R2 | accounts::administrator_code_gets_a_locked_out_person_back_in |
| FO1, FO2 | spec::fo1_fo2_fo3_focus_sections_in_order_and_updates_age_out · collaboration::invite_accept_and_contribute |
| FO3 | spec::go2_fo3_fo4_empty_states · spec::fo1_fo2_fo3_… · collaboration::invite_accept_and_contribute |
| FO3a | collaboration::watchers_hear_about_outlook_changes_only · focus::daily_check_reports_dates_slipping |
| FO4 | focus::* · spec::go2_fo3_fo4_empty_states · browser "Focus ranks next steps and can start one" |
| FO5 | spec::fo5_gp1_gp4_t1_titles_of_private_goals_never_leak |
| GO1 | spec::go1_your_goals_come_first · goals::break_a_goal_down_into_a_path (four lines, no counts) · goals::break_a_goal_down_into_a_path · forecasts::goal_page_shows_dates_and_the_critical_path · goals::access_follows_ownership_roles_and_privacy (space pill) · teams::t3_t4_… ("Shared from") |
| GO2 | spec::go2_fo3_fo4_empty_states · goals::break_a_goal_down_into_a_path |
| GO3 | goals::links_refuse_loops_and_keep_tasks_attached |
| GO4 | goals::archive_restore_and_purge · access::archived_items_are_for_owners_only |
| GO5 | goals::access_follows_ownership_roles_and_privacy · teams::t1_t20_nothing_crosses_between_spaces |
| GO6 | spec::go6_a_malformed_parent_creates_nothing |
| GP1 | spec::fo5_gp1_gp4_t1_… |
| GP2 | goals::break_a_goal_down_into_a_path · goals::task_progress_and_achieving_the_goal · spec::gp2_gp3_… |
| GP3 | forecasts::* · spec::gp2_gp3_the_stamp_and_whose_calendar_dates_use · goals::risks_keep_their_likelihood_history (top risks) |
| GP4 | forecasts::goal_page_shows_dates_and_the_critical_path · goals::break_a_goal_down_into_a_path · spec::fo5_… · browser "a goal shows its forecast" (tracing) |
| GP5 | forecasts::empty_goals_beneath_are_flagged_until_sized_or_broken_down · spec::go2_fo3_fo4_empty_states |
| GP6 | goals::access_follows_ownership_roles_and_privacy |
| GP7 | goals::task_progress_and_achieving_the_goal · spec::gp7_only_archive_sits_in_the_red_box · collaboration::ownership_transfer_needs_acceptance |
| GP8, GP10 | goals::archive_restore_and_purge · access::archived_items_are_for_owners_only |
| GP9 | collaboration::invite_accept_and_contribute · collaboration::watchers_hear_… · collaboration::private_goals_are_not_watchable_… · teams::t16_roles_and_ownership_only_for_members · teams::t3_t4_… (shared readers) |
| GP11 | spec::gp2_gp3_the_stamp_and_whose_calendar_dates_use |
| TP1 | forecasts::goal_page_shows_dates_and_the_critical_path · spec::fo5_… (breadcrumbs) |
| TP2 | goals::task_progress_and_achieving_the_goal · goals::access_follows_ownership_roles_and_privacy |
| TP3 | spec::tp3_l1_l5_connections_and_their_limits |
| TP4 | goals::links_refuse_loops_and_keep_tasks_attached |
| TP5 | goals::archive_restore_and_purge · goals::access_follows_ownership_roles_and_privacy |
| L1 | goals::links_refuse_loops_and_keep_tasks_attached · spec::tp3_l1_l5_… · access::goals_cannot_contain_themselves |
| L2 | spec::l2_contributors_cannot_take_or_expose_work_by_relinking · access::relinking_must_not_change_control |
| L3 | goals::links_refuse_loops_and_keep_tasks_attached |
| L4 | goals::links_refuse_loops_and_keep_tasks_attached |
| L5 | goals::risks_keep_their_likelihood_history · spec::tp3_l1_l5_… |
| A1, A2 | goals::archive_restore_and_purge · access::archived_items_are_for_owners_only |
| S1 | accounts::settings_save_and_validate · accounts::turning_on_2fa_gives_recovery_codes_that_work_once |
| S1a | accounts::turning_on_2fa_gives_recovery_codes_that_work_once · spec::s1a_2fa_setup_offers_a_way_out |
| S2 | admin::there_is_always_an_administrator · spec::s2_notices_come_from_a_fixed_list |
| S2a | accounts::sign_up_follows_the_administrators_choice · accounts::administrator_code_… · accounts::turning_on_2fa_… |
| S3 | spec::g8_v2_s3_… · accounts::sign_up_follows_the_administrators_choice |
| S4 | accounts::* · admin::* · admin::t17_administrators_see_nothing_of_teams · goals::archive_restore_and_purge (retention) |
| S5 | launch::export_holds_what_you_can_see |
| D1 | admin::d1_t18_deleting_an_account_leaves_teams_and_deletes_the_personal_space |
| D2 | admin::d1_t18_… · spec::d2_t1_a_declined_transfer_leaves_the_owner_in_place |
| D3 | spec::d3_i1_handover_replaces_earlier_offers_and_archived_invitations_wait |
| D4 | admin::deleting_an_account_hands_work_over · spec::d4_a_deleted_account_keeps_its_username |
| T1 | collaboration::ownership_transfer_needs_acceptance · spec::fo5_… · spec::d2_t1_… · teams::t16_roles_and_ownership_only_for_members |
| I1 | collaboration::invite_accept_and_contribute · collaboration::declined_and_expired_invitations · spec::d3_i1_… · teams::t16_roles_and_ownership_only_for_members |
| SE1 | spec::se1_idle_sessions_are_purged |
| SE2 | security::se2_cookie_flags |
| GO7 | teams::t1_t20_nothing_crosses_between_spaces · teams::t26_names_are_unique_beside_each_other (parent you're not in) · browser "make a team, bring someone in with a link…" |
| GP12 | teams::t3_t4_sharing_gives_read_and_watch_and_nothing_more · teams::t9_t12_policies_decide_and_changes_end_shares |
| GP13 | teams::t27_personal_goals_move_into_a_team_whole · browser "make a team, bring someone in with a link, move a goal in and invite them to it" |
| TM1 | teams::t26_names_are_unique_beside_each_other · teams::t15_invitation_links_work_once (first member) · admin::t17_… (no teams) |
| TM2 | teams::t1_t20_… · teams::t15_… (404 before joining) · admin::t17_… |
| TM3 | teams::t15_invitation_links_work_once |
| TM4 | teams::t15_invitation_links_work_once · teams::t15_a_signed_out_invitee_comes_back_to_the_link · browser "make a team…" |
| TM5 | teams::t13_p10_leaving_and_removal_keep_work_in_the_team · teams::p2_p5_… (only a manager removes a manager) · teams::t16_… · admin::d1_t18_… (claiming) |
| TM6 | teams::t14_the_last_member_leaving_ends_the_team · teams::t14_someone_joining_at_the_last_moment_stops_the_end · teams::t13_p10_… (name typed) |
| TM7 | teams::t15_… (joined) · teams::t13_p10_… (removed) · teams::t14_… (parent ended, sharing ended) · teams::p3_p7_… (moved, declined, a team joined beneath) · teams::t31_t33_… (made a manager, none, withdrawn) · teams::p2_p5_… (no manager of its own) · teams::t9_t12_… |
| TM8 | teams::p3_p7_… (only managers are asked) · teams::p7_… (managers of the organization left) · teams::t31_t33_… (offers) · teams::p2_p5_… (offers from above) · teams::t3_t4_… (shares wait for no one) |
| TM9 | teams::t27_personal_goals_move_into_a_team_whole |
| TM10 | teams::p3_hidden_names_stay_out_of_view · teams.rs (core) hidden_names_collapse_out_of_the_outline · core teams::managers_see_every_name_beneath_them |
| TM11 | teams::t15_a_signed_out_invitee_comes_back_to_the_link · session::next_tests |
| TM12 | teams::t31_t33_managers_add_managers_and_step_down · teams::p4_stepping_down_leaves_management_through_a_team_above · teams::p2_p5_only_a_manager_removes_a_manager_and_managers_appoint_beneath · teams::t32_p25_… (creator is manager) |
| SH1 | teams::t3_t4_… · teams::t9_t12_… · core teams::default_policy_opens_the_whole_tree_and_nothing_else |
| SH2 | teams::t3_t4_… (shared at once, nothing to accept) · teams::t9_t12_… |
| SH3 | teams::t3_t4_sharing_gives_read_and_watch_and_nothing_more · teams::t3_export_of_a_shared_goal_names_no_one_from_the_other_team · core access::shares_give_read_and_watch_beneath_and_never_more |
| SH4 | teams::t3_t4_… (stop) |
| HI1 | teams::p3_p7_only_managers_move_teams · teams::p7_a_move_needs_the_organizations_it_leaves_and_joins · teams::t32_p25_a_new_team_beneath_another_waits_for_its_manager · teams::t31_t33_… (no manager, waiting, withdrawn) · core teams::moves_need_the_organizations_they_leave_and_join · core teams::managers_above_manage_everything_beneath |
| HI2 | teams::t9_t12_… · core teams::policies_name_relations · core teams::relations_from_each_side |
| HI3 | teams::p3_only_managers_change_limits · core teams::ceilings_bind_the_whole_subtree · core teams::names_under_a_ceiling_stay_inside |
| HI4 | teams::t9_t12_policies_decide_and_changes_end_shares · teams::t12_shares_no_longer_allowed_end_at_startup |
| IS1 | teams::t1_t20_nothing_crosses_between_spaces · core access::nothing_crosses_a_space_without_a_share · core access::one_pass_access_matches_the_rules (isolation check on random graphs) |
| IS2 | teams::t21_one_teams_edits_never_recompute_anothers_forecast |
| IS3 | teams::t2_links_and_needs_never_cross_spaces |
| IS4 | teams::t23_ids_are_random_and_updates_read_by_time · util id_tests |
| IS5 | teams::t19_upgrade_moves_everything_into_personal_spaces |
| GO8 | goals::go8_goals_need_a_why · browser "break a goal down and track a task" (the browser asks for it) |
| HI5 | teams::hi5_policies_can_be_inherited_whole_or_row_by_row · browser "inheriting a policy locks what it affects; unticking keeps the values (HI5)" · core teams::inherited_rows_follow_the_team_above_all_the_way_up · core teams::inheriting_never_loosens_a_limit_above |
| HI6 | teams::hi6_a_policy_preview_shows_the_effect_and_saves_nothing · browser "inheriting a policy locks what it affects…" (live preview, nothing saved) |
| API1 | api::api1_requests_need_a_valid_bearer_token_and_never_a_cookie · api::api5_sign_in_with_fluxo_from_consent_to_refresh (refresh tokens aren't bearer tokens) |
| API2 | api::api8_personal_tokens_are_made_in_settings_shown_once_and_revoked (insufficient_scope) · api::api2_the_scope_is_checked_before_the_body · api scope unit tests |
| API3 | api::api3_every_website_form_is_in_the_api_or_kept_to_the_browser · api::api3_every_endpoint_is_exercised_here · api::api3_roles_ownership_shares_and_moves · api::api3_managers_links_members_and_moves · api::api3_goals_and_tasks_are_made_and_changed_as_on_the_website · api::api3_a_token_sees_and_does_only_what_its_person_may · api::api3_teams_links_joining_and_policies · api::api3_focus_updates_and_the_working_calendar |
| API4 | api::api4_conventions_discovery_paging_methods_and_no_caching · api::api4_bodies_take_only_their_own_fields_of_the_right_type · api::api3_goals_and_tasks_are_made_and_changed_as_on_the_website (title, estimate, needs itself) · api::api3_focus_updates_and_the_working_calendar (time zone) · api v1 unit tests |
| API5 | api::api5_sign_in_with_fluxo_from_consent_to_refresh · api::api5_a_code_used_twice_ends_the_access_it_gave · api::api5_bad_requests_stay_at_fluxo_and_answers_go_back_to_the_app · api::api5_whoever_finds_a_token_can_revoke_it · api client unit tests |
| API6 | api::api6_any_origin_may_call_the_api_but_never_with_cookies |
| API7 | api::api7_tokens_are_rate_limited · api::api7_wrong_tokens_are_limited_per_address · api limits unit tests |
| API8 | api::api8_personal_tokens_are_made_in_settings_shown_once_and_revoked · api::api5_sign_in_with_fluxo_from_consent_to_refresh (connected app listed) |
| API9 | api::api9_recovery_ends_every_token · api::api1_requests_need_a_valid_bearer_token_and_never_a_cookie (expiry, owing a new password) |
| API10 | api::api10_no_token_reaches_the_account_tokens_or_administrator_tools · api scope unit test |
| ST1 | stats::st1_an_hour_of_use_is_recorded_once_from_pages_and_the_api · stats::st1_deleting_an_account_deletes_its_activity · stats::st2_the_catch_up_fills_in_the_past_and_keeps_teams_history (team activity) · stats unit tests (25 months) |
| ST2 | stats::st2_the_catch_up_fills_in_the_past_and_keeps_teams_history |
| ST3 | stats_page::tests::growth_accounting_splits_new_retained_resurrected_lapsed_and_churned · stats_page::tests::teams_size_by_median_and_by_who_grew · stats::st5_the_page_shows_growth_by_day_week_and_month |
| ST4 | stats::st4_only_administrators_see_statistics · api::api10_no_token_reaches_the_account_tokens_or_administrator_tools |
| ST5 | stats::st5_the_page_shows_growth_by_day_week_and_month · stats::st5_a_new_instance_shows_zeros_not_errors · stats_page unit tests (periods, changes) |
| ST6 | stats::st6_days_are_counted_in_utc_or_the_viewers_time_zone · stats_page::tests::days_are_counted_in_the_chosen_zone |
| ST7 | charts unit tests · stats::st5_the_page_shows_growth_by_day_week_and_month · stats::st7_growth_charts_show_the_series_chosen · flows.spec.mjs (WCAG, phone width) |
