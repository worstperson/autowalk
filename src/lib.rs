//! Auto-walk: press the bound key to start walking forward, press it again (or press the
//! game's forward key, default W) to stop.
//!
//! * The key is registered on Options > Controls (default K); the player's binding is kept by
//!   the game, as for any mod key.
//! * Two settings live on the mod's page in Options > Mods:
//!   - "Run while auto-walking" (default on): auto-walk also sprints.
//!   - "Double-tap forward to sprint" (default on): puts back the vanilla double-tap sprint,
//!     which the game turns off for as long as any mod listens to `movement_input`.
//! * The on/off state lives only in memory. It starts off, is never written anywhere, and is
//!   cleared whenever there is no local player (title screen, after leaving a world), so every
//!   world starts with it off.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use mod_api::prelude::{ClientInputClientHost, ConfigClientHost};
use mod_api::{
    ClientHost, ClientTickPreEvent, Hooks, KeyConflictContext, KeyRegistration,
    MovementInputEvent, RegistrationContext, Registrar, SettingSpec,
};

/// The mod id in `horizon-mod.toml`, which `consume_click` needs.
const MOD_ID: &str = "autowalk";
/// The key's id, unique within this mod.
const TOGGLE: &str = "toggle";
/// Setting keys (`a-z`, `0-9`, `_`, `-`, `.`).
const RUN_SETTING: &str = "run-while-auto-walking";
const DOUBLE_TAP_SETTING: &str = "double-tap-sprint";
/// Ticks a second forward press may follow the first and still count as a double tap (vanilla's 7).
const DOUBLE_TAP_WINDOW: u8 = 7;

#[derive(Default)]
struct AutoWalk {
    /// Auto-walk is on.
    on: AtomicBool,
    /// Whether the raw forward key was down on the previous movement tick.
    was_forward: AtomicBool,
    /// Ticks left in which a fresh forward press counts as the second tap.
    tap_window: AtomicU8,
    /// A double tap happened and forward has been held since: request sprint.
    tap_sprint: AtomicBool,
}

impl AutoWalk {
    /// Vanilla's double-tap sprint, for when auto-walk is off. `forward` is the raw forward key.
    fn double_tap(&self, host: &dyn ClientHost, event: &mut MovementInputEvent, forward: bool) {
        if host.setting_bool(DOUBLE_TAP_SETTING) != Some(true) {
            self.tap_window.store(0, Ordering::Relaxed);
            self.tap_sprint.store(false, Ordering::Relaxed);
            return;
        }
        let window = self.tap_window.load(Ordering::Relaxed);
        if window > 0 {
            self.tap_window.store(window - 1, Ordering::Relaxed);
        }
        if !forward {
            // Letting go of forward ends the sprint, as in vanilla.
            self.tap_sprint.store(false, Ordering::Relaxed);
        } else if !self.was_forward.load(Ordering::Relaxed) && !event.sneak && !event.sprint {
            // A fresh forward press while not already sprinting (by the sprint key) or sneaking.
            if window > 0 {
                self.tap_sprint.store(true, Ordering::Relaxed);
            } else {
                self.tap_window.store(DOUBLE_TAP_WINDOW, Ordering::Relaxed);
            }
        }
        if self.tap_sprint.load(Ordering::Relaxed) {
            event.sprint = true;
        }
    }
}

#[mod_api::horizon_mod]
impl Hooks for AutoWalk {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        r.register_key_mapping(
            KeyRegistration::new(TOGGLE, "key.keyboard.k")
                .label("Toggle Auto-Walk")
                .context(KeyConflictContext::InGame),
        );
        // A refused setting (bad key, or registered twice) is not fatal: its reads fall back
        // to the defaults below.
        let _ = r.register_setting(
            SettingSpec::toggle(RUN_SETTING, "Run while auto-walking", true)
                .tooltip("Auto-walk also sprints, so you run until you toggle it off."),
        );
        let _ = r.register_setting(
            SettingSpec::toggle(DOUBLE_TAP_SETTING, "Double-tap forward to sprint", true)
                .tooltip(
                    "Tap the forward key twice quickly to sprint, as in vanilla. \
                     Any mod that listens to movement turns the vanilla version off.",
                ),
        );
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _: &mut ClientTickPreEvent) {
        // No local player: title screen, or a world was left. Start the next world off.
        if host.local_player().is_none() {
            self.on.store(false, Ordering::Relaxed);
            return;
        }
        // Clicks only accrue with no screen open, so the key does nothing in menus.
        // Drain them all so a held key's auto-repeat flips the state once per tick at most.
        let mut pressed = false;
        while host.consume_click(MOD_ID, TOGGLE) {
            pressed = true;
        }
        if pressed {
            self.on.fetch_xor(true, Ordering::Relaxed);
        }
    }

    fn movement_input(&self, host: &dyn ClientHost, event: &mut MovementInputEvent) {
        let raw_forward = event.forward_key;
        // Any forward input (default W) untoggles auto-walk.
        if raw_forward && self.on.load(Ordering::Relaxed) {
            self.on.store(false, Ordering::Relaxed);
        }
        if self.on.load(Ordering::Relaxed) {
            // A changed direction key makes the game recompute the axes from the four keys,
            // so set the key; the axis is set too for completeness. Holding S cancels it
            // out while held (opposite keys cancel), then walking resumes.
            event.forward_key = true;
            event.forward = 1.0;
            // The game still applies its own sprint rules (enough food, not sneaking, no slow
            // item use), so this is a request.
            if host.setting_bool(RUN_SETTING) != Some(false) {
                event.sprint = true;
            }
            self.tap_window.store(0, Ordering::Relaxed);
            self.tap_sprint.store(false, Ordering::Relaxed);
        } else {
            self.double_tap(host, event, raw_forward);
        }
        self.was_forward.store(raw_forward, Ordering::Relaxed);
    }
}
