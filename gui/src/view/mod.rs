//! Rune view layer for `iroh-toolbox-gui`.
//!
//! Only `view/` and `main.rs` import `rune` or `rune_kit`.

pub mod chat;
pub mod diagnostics;
pub mod main_screen;
pub mod number;
pub mod pair;
pub mod passphrase;
pub mod peer_name;
pub mod quit;
pub mod receive_code;
pub mod remove_peer;
pub mod rename;
pub mod replace;
pub mod send;

use rune::{Color, Cx, El, SecretInput, TextEdit};
use rune_kit::Kit;

use crate::GuiApp;
use crate::state::{Modal, PendingQuestion};

/// Rune-owned text/secret editor models and transient drag-hover state, kept separate from
/// toolkit-free [`crate::state::AppState`].
#[derive(Default)]
pub struct ViewInputs {
    pub passphrase: SecretInput,
    pub code: TextEdit,
    pub receive_code: TextEdit,
    pub diag_peer: rune_kit::SelectState,
    pub ping_count: rune_kit::SelectState,
    pub bench_direction: rune_kit::SelectState,
    pub bench_size: rune_kit::SelectState,
    pub number: TextEdit,
    pub peer_name: TextEdit,
    pub rename: TextEdit,
    pub chat_code: TextEdit,
    pub chat_draft: TextEdit,
    pub drop_hover: bool,
    pub drop_rejected_hover: bool,
}

/// Builds the active [`Kit`] for `cx`, following system light/dark appearance and
/// increased-contrast preferences while guaranteeing every text token clears its WCAG floor.
pub fn kit_for<S>(cx: &Cx<S>, theme_override: Option<bool>) -> Kit {
    let dark = theme_override.unwrap_or_else(|| cx.system_dark());
    let base = Kit::neutral(dark);
    let adapted = if cx.system_increased_contrast() {
        base.increased_contrast()
    } else {
        base
    };
    legible_controls(with_accent(adapted).legible_text())
}

pub fn accent(k: &Kit) -> Color {
    k.c.bg_contrast
}

pub fn with_accent(mut k: Kit) -> Kit {
    if k.c.bg_base.contrast(Color::srgb_u8(0, 0, 0)) < 3.0 {
        k.c.bg_contrast = Color::srgb_u8(122, 241, 192);
        k.c.text_contrast = Color::srgb_u8(8, 29, 22);
    } else {
        k.c.bg_contrast = Color::srgb_u8(9, 107, 86);
        k.c.text_contrast = Color::srgb_u8(255, 255, 255);
    }
    k
}

/// Lowest contrast between the edge of a control and what surrounds it (WCAG 2.2, 1.4.11).
pub const CONTROL_CONTRAST: f32 = 3.0;

/// Gives buttons and text fields a visible edge: the neutral theme draws them almost
/// in the colour of the page. Separators, cards and badges keep their discreet lines.
pub fn legible_controls(mut k: Kit) -> Kit {
    let edge = control_edge(&k);
    // The sharp layer of the button elevation is its outline; the blurred one is its shadow.
    for shadow in &mut k.elevation.button_neutral {
        if shadow.blur == 0.0 {
            shadow.color = edge;
        }
    }
    k
}

/// Edge colour of a control placed on the page or on a card.
pub fn control_edge(k: &Kit) -> Color {
    raise_contrast(
        k.c.border_base,
        k.c.text_base,
        &[k.c.bg_base, k.c.layer_01],
        CONTROL_CONTRAST,
    )
}

/// The kit for switches. In the neutral theme, an enabled switch that is off is fainter than
/// a disabled one. These tokens also colour badges and progress bars, hence a separate kit.
pub fn switch_kit(k: &Kit) -> Kit {
    let mut k = k.clone();
    // The track must stand out from the page, and the thumb from the track.
    let track = raise_contrast(
        control_edge(&k),
        k.c.text_base,
        &[k.c.bg_base, k.c.layer_01, k.c.std_icon_invert],
        CONTROL_CONTRAST,
    );
    k.c.surface_base = track;
    k.c.border_weak = track;
    k.c.surface_hover = track;
    k.c.border_hover = k.c.text_base;
    // A disabled switch recedes instead.
    let faint = k.c.bg_base.mix(k.c.text_base, 0.10);
    k.c.surface_disabled = k.c.bg_base.mix(k.c.text_base, 0.04);
    k.c.border_disabled = faint;
    k.c.std_icon = faint;
    k
}

/// Moves `color` towards `ink` until it reaches `floor` against every surface.
fn raise_contrast(color: Color, ink: Color, surfaces: &[Color], floor: f32) -> Color {
    // An edge drawn with transparency is first flattened on the page.
    let start = surfaces[0].mix(color.alpha(1.0), color.a);
    (0..=100)
        .map(|step| start.mix(ink, step as f32 / 100.0))
        .find(|candidate| surfaces.iter().all(|s| candidate.contrast(*s) >= floor))
        .unwrap_or(ink)
}

/// Root Rune view rendering the main screen plus any active modal or security question overlay.
pub fn render(app: &GuiApp, cx: &mut Cx<GuiApp>) -> El {
    let k = kit_for(cx, app.state.theme_override);
    let mut layer = Vec::new();
    let (width, height) = cx.window_size();
    let body = main_screen::build(app, &k, &mut layer, width < 600.0 || height < 500.0);

    // Mount user-initiated modals first, then security/confirmation questions above them.
    diagnostics::reminder(app, &k, &mut layer);
    diagnostics::results(app, &k, &mut layer);
    main_screen::discard_confirmation(app, &k, &mut layer);
    main_screen::inbox_confirmation(app, &k, &mut layer);
    chat::leave_confirmation(app, &k, &mut layer);
    pair::build(app, &k, &mut layer);
    rename::build(app, &k, &mut layer);
    remove_peer::build(app, &k, &mut layer);

    // Leaving comes before any open question, which is shown again if the user stays.
    if matches!(app.state.modal, Some(Modal::QuitConfirm { .. })) {
        quit::build(app, &k, &mut layer);
    } else if let Some(question) = app.state.active_question() {
        match question {
            PendingQuestion::Passphrase { .. } => passphrase::build(app, &k, &mut layer),
            PendingQuestion::Number { .. } => number::build(app, &k, &mut layer),
            PendingQuestion::Replace { .. } => replace::build(app, &k, &mut layer),
            PendingQuestion::PeerName { .. } => peer_name::build(app, &k, &mut layer),
        }
    }

    rune_kit::root(body, layer)
}
