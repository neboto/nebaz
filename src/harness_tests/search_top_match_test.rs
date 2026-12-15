//! A new search lands on its top match (#251, neboto-tui#391); a rebuild
//! of the same search (a page streaming in, watch, a sort) keeps the row.

use super::mocks::vm;
use super::*;

async fn on_a_weaker_match() -> Harness {
    let mut h = Harness::new().await;
    h.open(JumpView::VirtualMachines).await;
    h.land(vec![vm("web", "westeurope"), vm("app-wide-eastbound", "westeurope")]).await;
    // The cursor on the row that matches `web` least well.
    while h.selected_id().is_some_and(|id| !id.ends_with("/app-wide-eastbound")) {
        h.press(KeyCode::Char('j')).await;
    }
    h
}

fn top(h: &Harness) -> String {
    h.visible_names().first().cloned().unwrap_or_default()
}

#[tokio::test]
async fn typing_a_query_lands_on_the_top_match() {
    let mut h = on_a_weaker_match().await;
    h.press(KeyCode::Char('/')).await;
    h.type_str("web").await;
    let names = h.visible_names();
    assert!(names.contains(&"app-wide-eastbound".to_string()), "still a match: {names:?}");
    assert_eq!(top(&h), "web");
    assert!(h.selected_id().unwrap().ends_with("/web"), "{:?} in {names:?}", h.selected_id());

    // ⏎ keeps the query and the top match.
    h.press(KeyCode::Enter).await;
    assert!(h.selected_id().unwrap().ends_with("/web"));
}

#[tokio::test]
async fn a_rebuild_of_the_same_search_keeps_the_row() {
    let mut h = on_a_weaker_match().await;
    h.press(KeyCode::Char('/')).await;
    h.type_str("web").await;
    h.press(KeyCode::Enter).await;
    // Move to the weaker match; a rebuild with the same query stays there.
    while h.selected_id().is_some_and(|id| !id.ends_with("/app-wide-eastbound")) {
        h.press(KeyCode::Char('j')).await;
    }
    h.app.update_search();
    assert!(h.selected_id().unwrap().ends_with("/app-wide-eastbound"));

    // Clearing the search keeps the row it found.
    h.press(KeyCode::Char('/')).await;
    h.press(KeyCode::Esc).await;
    assert!(h.selected_id().unwrap().ends_with("/app-wide-eastbound"), "{:?}", h.selected_id());
}
