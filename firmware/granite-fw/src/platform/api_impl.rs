//! The platform side of the HTTP API's contract
//! (`granite_core::api`): the traits [`crate::http::HttpCtx`] wants, and
//! [`http_ctx`], which builds one.
//!
//! Every handler, every authentication rule and every JSON shape lives in
//! `granite-core/src/api.rs`, which is host-tested. This file is the
//! adapter from those traits to the platform layer, and nothing else.
//!
//! ### Locking
//!
//! `http.rs` documents the order it takes its guards in
//! (`auth -> store -> platform -> identity -> net -> ota -> rng ->
//! config -> observed`) and holds the **config write guard for a whole
//! request**. Nothing in this file may therefore touch
//! [`Platform::config`]: a handler that asked for, say, the broker state
//! would deadlock against the guard its own request is holding. That is
//! why [`Platform::mqtt`] exists as a separate mutex and why
//! [`NetControl::stage_and_apply`] works from the JSON it is handed
//! rather than from the live config. It is also why a revert does not put
//! the stored section back itself: the book remembers that it is owed,
//! [`tick`] hands it out, and the config-watch thread, which holds no
//! guard, carries it out.

use std::sync::{Arc, Mutex, PoisonError};

use granite_core::api::{
    Identity as ApiIdentity, MqttStatus, NetControl, NetStatus as ApiNetStatus, OtaStatus,
    Platform as ApiPlatform, Rng, StagedInfo, Store as ApiStore,
};
use granite_core::config::{Config, Section, Secrets, SwitchId};
use granite_core::confirm::{self, ConfirmAction, ConfirmBook, ConfirmEvent, Stage, Why};
use granite_core::dispatch::{SwitchRequest, SwitchVerb};
use granite_core::hal::BootReason;
use granite_core::image::SlotState;
use granite_core::msg::{Event, EventKind};

use super::store::{RECOVERY_TOKEN_KEY, TOKEN_SHOWN_KEY};
use super::{Platform, identity, logring, ota};
use crate::http::{CommandChannel, HttpCtx};

/// HTTPS port (ADR component 8).
pub const HTTPS_PORT: u16 = 443;
/// Plain HTTP port; serves `/id` and a redirect only.
pub const HTTP_PORT: u16 = 80;

// ---------------------------------------------------------------------
// api::Platform
// ---------------------------------------------------------------------

/// System state for the status and maintenance pages.
pub struct PlatformApi(pub Arc<Platform>);

impl ApiPlatform for PlatformApi {
    fn fw_version(&self) -> String {
        super::FW_VERSION.to_string()
    }

    fn fw_commit(&self) -> Option<String> {
        Some(super::FW_COMMIT.to_string())
    }

    fn fw_built(&self) -> Option<String> {
        Some(super::FW_BUILT.to_string())
    }

    fn uptime_s(&self) -> u32 {
        (super::now_ms() / 1000) as u32
    }

    fn boot_reason(&self) -> BootReason {
        super::boot_reason()
    }

    fn crash(&self) -> granite_core::crash::CrashState {
        super::crash::state()
    }

    fn crash_ack(&mut self, clear: bool) {
        super::crash::ack(clear);
    }

    fn free_heap(&self) -> u32 {
        super::mem::free()
    }

    fn net(&self) -> ApiNetStatus {
        let s = self.0.net.status();
        ApiNetStatus {
            link_up: s.link,
            ip_mode: s.mode.as_str().to_string(),
            ip: s.ip,
            netmask: s.netmask,
            gateway: s.gateway,
            // The DNS servers live in the config, which a request already
            // holds; the page reads them from the config section instead.
            dns: Vec::new(),
            hostname: s.hostname,
            dhcp_fallback: s.deadman_fired,
            sntp_synced: s.time_synced,
        }
    }

    fn mqtt(&self) -> MqttStatus {
        self.0.mqtt_status()
    }

    fn ota(&self) -> OtaStatus {
        let state = ota::ota_state();
        let slots = ota::slots();
        OtaStatus {
            running: slots
                .iter()
                .find(|s| s.state == SlotState::Running)
                .map(|s| s.label.clone())
                .unwrap_or_default(),
            state: state.as_str().to_string(),
            pending_verify: state == ota::OtaState::Pending,
            validate_left_s: ota::validate_left_s(),
            key_id: super::app_elf_sha256_short(),
            // Only an image that proved itself: ESP-IDF refuses an empty
            // or failed slot, and one that was never booted is not
            // "previous".
            rollback_available: slots.iter().any(|s| s.state == SlotState::Valid),
            slots,
        }
    }

    fn log_tail(&self, lines: usize) -> Vec<String> {
        logring::tail(lines)
    }

    fn ota_rollback(&mut self) -> Result<(), String> {
        // Marks the running image invalid and reboots into the previous
        // slot. Only returns when ESP-IDF refused, which it does when
        // there is no other app to go back to.
        let e = ota::mark_invalid_and_reboot();
        Err(format!("rollback refused: {e}"))
    }

    fn ota_mark_valid(&mut self) -> Result<(), String> {
        ota::mark_valid().map_err(|e| e.to_string())
    }

    fn event(&mut self, kind: EventKind) {
        self.0.publish(Event::new(super::now_ms(), kind));
    }
}

// ---------------------------------------------------------------------
// api::Identity
// ---------------------------------------------------------------------

/// Identity and recovery (ADR component 13).
pub struct IdentityApi(pub Arc<Platform>);

impl ApiIdentity for IdentityApi {
    fn device_id(&self) -> String {
        self.0.identity.device_id.clone()
    }

    fn mac(&self) -> String {
        identity::mac_string(&self.0.identity.mac)
    }

    fn cert_sha256(&self) -> String {
        self.0.identity.cert_sha256.clone()
    }

    fn recovery_token_once(&mut self) -> Option<String> {
        let mut store = self.0.store.lock().ok()?;
        if matches!(store.factory_get(TOKEN_SHOWN_KEY), Ok(Some(_))) {
            return None;
        }
        // The flag goes into `factory`, which a factory reset keeps, so a
        // reboot in the middle of first setup cannot turn the token into
        // something the page shows a second time.
        if let Err(e) = store.factory_set(TOKEN_SHOWN_KEY, "1") {
            log::error!("recovery token shown flag could not be stored: {e}");
            return None;
        }
        log::warn!("recovery token handed to the setup page; it will not be shown again");
        Some(self.0.identity.recovery_token.clone())
    }

    fn verify_recovery_token(&mut self, token: &str) -> bool {
        // Read the token back from `factory` rather than trusting the copy
        // in RAM: this is the path that erases the board.
        let stored = match self.0.store.lock() {
            Ok(mut store) => store
                .factory_get(RECOVERY_TOKEN_KEY)
                .unwrap_or(None)
                .unwrap_or_default(),
            Err(_) => return false,
        };
        identity::recovery_token_matches(&stored, token)
    }

    fn verify_fleet_sig(&self, message: &[u8], sig: &str) -> bool {
        identity::verify_fleet_sig(self.0.identity.fleet_pubkey_pem.as_deref(), message, sig)
    }

    fn set_fleet_pubkey(&mut self, pem: &str) -> Result<(), String> {
        let mut store = self.0.store.lock().map_err(|_| "the store is locked")?;
        identity::set_fleet_pubkey(&mut store, pem)
    }

    fn set_device_cert(&mut self, cert_pem: &str, key_pem: &str) -> Result<(), String> {
        if !cert_pem.contains("BEGIN CERTIFICATE") {
            return Err(String::from("that is not a PEM certificate"));
        }
        if !key_pem.contains("PRIVATE KEY") {
            return Err(String::from("that is not a PEM private key"));
        }
        // Straight into `factory`, the namespace a factory reset keeps
        // (ADR component 10, "device cert if kept"), so an uploaded pair
        // survives a reset like a generated one and nothing has to be
        // migrated out of `secrets` on the next boot.
        let mut store = self.0.store.lock().map_err(|_| "the store is locked")?;
        store
            .save_device_cert(cert_pem)
            .map_err(|e| e.to_string())?;
        store.save_device_key(key_pem).map_err(|e| e.to_string())?;
        log::warn!(
            "device certificate replaced; the HTTPS server cannot swap its TLS configuration \
             while it runs, so it serves the new one after the next reboot"
        );
        Ok(())
    }
}

// ---------------------------------------------------------------------
// Staged sections: one book, one deadline (ADR component 6)
// ---------------------------------------------------------------------

/// Every section that is not on its stored value, for the whole firmware
/// (`granite_core::confirm` is the state machine).
///
/// It is global because three paths stage (the HTTP API, a `config_set`
/// through the dispatcher, an import) and four more read: the config-watch
/// thread that enforces the deadline, the network thread that watches over
/// it, the MQTT worker on `auto_confirm_on_connect` and the switch worker.
///
/// Lock order: the store first, then this, and nothing else is taken while
/// this is held. A step that goes with a write to the staging slot is made
/// under the store lock, so the slot and the book cannot disagree.
static BOOK: Mutex<ConfirmBook> = Mutex::new(ConfirmBook::new());

fn with_book<T>(f: impl FnOnce(&mut ConfirmBook) -> T) -> T {
    // Nothing in the machine panics half way, so a poisoned book is whole.
    f(&mut BOOK.lock().unwrap_or_else(PoisonError::into_inner))
}

fn feed(event: ConfirmEvent) -> Vec<ConfirmAction> {
    let now = super::now_ms();
    with_book(|book| {
        let (next, actions) = confirm::step(core::mem::take(book), event, now);
        *book = next;
        actions
    })
}

/// Write `json` into the staging slot of `section` and start (or restart)
/// the one window. On an error nothing is staged and the caller must not
/// make the value live.
pub fn stage(
    platform: &Platform,
    section: Section,
    json: &str,
    window_s: u32,
) -> Result<(), String> {
    let mut store = platform.store.lock().map_err(|_| "the store is locked")?;
    store
        .set_str(super::store::STAGE_NAMESPACE, section.key(), json)
        .map_err(|e| e.to_string())?;
    feed(ConfirmEvent::Staged { section, window_s });
    Ok(())
}

/// True while `section` is staged and unconfirmed.
pub fn is_staged(section: Section) -> bool {
    with_book(|book| book.generation(section).is_some())
}

/// True while the live value of `section` is not the confirmed one: it is
/// staged, or it was given up and the stored value is not back yet.
pub fn is_unsettled(section: Section) -> bool {
    with_book(|book| book.stage(section).is_some())
}

/// Everything that is staged, in staging order.
///
/// What the dispatcher is handed, so `config_confirm` and
/// `config_revert` can answer "nothing is staged" without reaching into
/// this book themselves (ADR 0001 component 6).
pub fn staged_sections() -> Vec<Section> {
    with_book(|book| book.staged())
}

/// What is staged, for the status page.
pub fn staged_info() -> Option<StagedInfo> {
    let now = super::now_ms();
    with_book(|book| {
        let sections = book.staged();
        (!sections.is_empty()).then(|| StagedInfo {
            sections,
            seconds_left: book.seconds_left(now),
        })
    })
}

/// Seconds left to confirm a staged `net` section, for the network status.
pub fn net_confirm_left_s() -> Option<u32> {
    let now = super::now_ms();
    with_book(|book| {
        book.generation(Section::Net)
            .map(|_| book.seconds_left(now))
    })
}

/// True when a `net` change is past its deadline and still live: the
/// network thread restarts by itself then.
pub fn net_overdue() -> bool {
    let now = super::now_ms();
    with_book(|book| book.net_overdue(now))
}

/// Confirm everything staged. False when nothing was; an error names what
/// could not be stored, which is still staged.
pub fn confirm_staged(platform: &Platform) -> Result<bool, String> {
    let actions = feed(ConfirmEvent::Confirm);
    if actions.is_empty() {
        return Ok(false);
    }
    promote(platform, &actions).map(|()| true)
}

/// Move staged sections into the stored configuration and report each.
///
/// This *is* the confirm: the HTTP API and the dispatcher get here for
/// everything staged, the MQTT worker through [`auto_confirm_mqtt`] for
/// the broker section alone.
fn promote(platform: &Platform, actions: &[ConfirmAction]) -> Result<(), String> {
    let mut failed: Vec<String> = Vec::new();
    for action in actions {
        let ConfirmAction::Promote {
            section,
            generation,
        } = *action
        else {
            continue;
        };
        let event = |ok| ConfirmEvent::Stored {
            section,
            generation,
            ok,
        };
        let stored = match platform.store.lock() {
            Ok(mut store) => {
                if with_book(|b| b.stage(section) != Some(Stage::Promoting { generation })) {
                    // Staged again meanwhile: the slot holds a value
                    // nobody has confirmed.
                    failed.push(format!("{section}: it was changed again"));
                    continue;
                }
                let stored = match store.promote_staged(section) {
                    Ok(true) => Ok(()),
                    Ok(false) => Err(String::from("the staging slot is empty")),
                    Err(e) => Err(e.to_string()),
                };
                feed(event(stored.is_ok()));
                stored
            }
            Err(_) => {
                feed(event(false));
                Err(String::from("the store is locked"))
            }
        };
        if let Err(e) = stored {
            log::error!("{section} could not be stored: {e}; it is still staged");
            failed.push(format!("{section}: {e}"));
            continue;
        }
        log::warn!("{section} confirmed and stored");
        // The switch holds the change in its running configuration and
        // nothing has been written to its flash yet; this is the one
        // place that lets the worker save it (ADR 0006 component 18).
        if let Some(which) = SwitchId::of_section(section)
            && !crate::switch::submit(SwitchRequest::new(which, SwitchVerb::Confirmed))
        {
            log::error!(
                "{which}: the worker is not running, so the confirmed switch configuration was \
                 not saved to the switch's flash"
            );
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "not confirmed, could not be stored: {}",
            failed.join("; ")
        ))
    }
}

/// Give up everything staged. False when nothing was.
pub fn revert_staged(platform: &Platform) -> bool {
    let actions = feed(ConfirmEvent::Revert);
    carry_out(platform, &actions);
    !actions.is_empty()
}

/// One pass of the deadline, for the config-watch thread. Returns the
/// sections whose stored value has to go back into the live configuration:
/// that takes the config guard, which this file may not (see the locking
/// note above). Each is asked for again until [`restored`] says it is done.
pub fn tick(platform: &Platform) -> Vec<(Section, Why)> {
    let actions = feed(ConfirmEvent::Tick);
    carry_out(platform, &actions);
    actions
        .iter()
        .filter_map(|action| match action {
            ConfirmAction::Restore { section, why } => Some((*section, *why)),
            _ => None,
        })
        .collect()
}

/// True while `section` still has to be restored: it was not staged again
/// in the meantime. To be asked with the config guard held.
pub fn is_restoring(section: Section) -> bool {
    with_book(|book| matches!(book.stage(section), Some(Stage::Restoring { .. })))
}

/// The stored value of `section` is live again.
pub fn restored(section: Section) {
    feed(ConfirmEvent::Restored { section });
}

/// The undo half of a revert.
///
/// `net` reboots (the live interface was changed under the session); the
/// others only need their stored section back in the live configuration.
fn carry_out(platform: &Platform, actions: &[ConfirmAction]) {
    for action in actions {
        match *action {
            ConfirmAction::Undo { section, why } => {
                log::error!("config: {section} {}; back to the stored value", why.as_str());
                if let Ok(mut store) = platform.store.lock()
                    && is_restoring(section)
                    && let Err(e) = store.clear_staged(section)
                {
                    log::error!("staging slot for {section} could not be cleared: {e}");
                }
                // The switch needs more than its stored section back in the
                // live config: what was applied to it has to be undone there
                // too. The worker plans from the switch's current state back
                // to the last confirmed one, and reboots the switch when that
                // cannot be done (ADR 0006 component 18).
                if let Some(which) = SwitchId::of_section(section)
                    && !crate::switch::submit(SwitchRequest::new(which, SwitchVerb::Revert))
                {
                    log::error!(
                        "{which}: the worker is not running, so the unconfirmed switch change \
                         was not undone; power-cycling the switch restores its saved \
                         configuration"
                    );
                }
            }
            ConfirmAction::Reboot => platform.net.revert(),
            ConfirmAction::Promote { .. } | ConfirmAction::Restore { .. } => {}
        }
    }
}

/// Which staging of the `mqtt` section `cfg` is, when it is the staged one.
///
/// The slot is compared and not only the book asked: a section is in the
/// book a moment before it is live, and a session built in that moment is
/// one with the old broker.
pub fn mqtt_generation(platform: &Platform, cfg: &Config) -> Option<u32> {
    with_book(|book| book.generation(Section::Mqtt))?;
    let json = cfg.section_json(Section::Mqtt).ok()?;
    let mut store = platform.store.lock().ok()?;
    let slot = store.staged_section(Section::Mqtt).ok()??;
    (slot == json)
        .then(|| with_book(|book| book.generation(Section::Mqtt)))
        .flatten()
}

/// `mqtt.auto_confirm_on_connect`: a broker session on the staged section
/// is the confirmation (ADR component 6), `generation` being the staging
/// that session was built from. Only `mqtt` is promoted - the ADR ties
/// auto-confirm to the broker change, so a `net` or `sec` change staged at
/// the same time still waits for its own confirm.
pub fn auto_confirm_mqtt(platform: &Platform, generation: u32) {
    let actions = feed(ConfirmEvent::ConfirmOne {
        section: Section::Mqtt,
        generation,
    });
    if actions.is_empty() || promote(platform, &actions).is_err() {
        return;
    }
    log::warn!("mqtt: the broker connected and auto_confirm_on_connect is set; section confirmed");
    platform.publish(Event::new(
        super::now_ms(),
        EventKind::Config {
            section: Some(Section::Mqtt),
            change: String::from("confirmed"),
            detail: Some(String::from("auto_confirm_on_connect")),
        },
    ));
}

// ---------------------------------------------------------------------
// api::NetControl
// ---------------------------------------------------------------------

/// Commit-confirmed configuration (ADR component 6).
///
/// `cfg` in NVS keeps the value that is running until a confirm promotes
/// the staging slot, so an unconfirmed change is undone by a reboot and
/// nothing has to remember a "previous" copy. The staged list itself lives
/// in [`BOOK`], not here: a request builds a fresh `NetControlApi`, and
/// the deadline has to outlive it.
pub struct NetControlApi {
    platform: Arc<Platform>,
}

impl NetControlApi {
    /// A fresh controller. Anything staged before the last reboot was
    /// already discarded by `platform::init`.
    pub fn new(platform: Arc<Platform>) -> Self {
        NetControlApi { platform }
    }
}

impl NetControl for NetControlApi {
    fn stage_and_apply(&mut self, section: Section, json: &str) -> Result<u32, String> {
        // The window comes from the staged net section when that is what
        // is changing, so a client that shortens t_confirm_s gets the
        // short window it asked for on the very change that sets it.
        let window = confirm::window_s(section, json);
        let new_net = if section == Section::Net {
            let cfg: granite_core::config::NetCfg =
                serde_json::from_str(json).map_err(|e| format!("net section: {e}"))?;
            Some(cfg)
        } else {
            None
        };
        stage(&self.platform, section, json, window)?;

        match new_net {
            Some(cfg) => self.platform.net.apply(&cfg),
            // `mqtt` and `sec` are applied live by the tasks that own
            // them: the MQTT worker rebuilds its client when the live
            // section differs and the config watcher pushes `sec.modbus`
            // into the Modbus supervisor. `put_section` writes the staged
            // value into the live config next, so both pick
            // it up within their refresh period, and the deadline in the
            // config-watch thread puts the stored value back if no confirm
            // arrives. The exception is a new device certificate: ESP-IDF's
            // HTTPS server cannot swap its TLS config in place, so that
            // one needs a reboot.
            None => log::warn!(
                "{section} staged and applied live; confirm within {window} s or the stored value \
                 comes back (a new device certificate needs a reboot either way)"
            ),
        }
        if let Some(which) = SwitchId::of_section(section) {
            // The switch worker is what applies this one: it reads the
            // switch, plans, applies the ops and keeps the snapshot a
            // revert goes back to, without saving anything to the
            // switch's flash (ADR 0006 component 18). Same call the
            // dispatcher's StageSection effect makes, so a change over
            // MQTT and one over HTTP take the same path.
            if !crate::switch::submit(SwitchRequest::new(which, SwitchVerb::Staged)) {
                log::error!(
                    "{which}: the worker is not running, so the staged switch section was not \
                     applied to the switch"
                );
            }
        }

        Ok(window)
    }

    fn confirm(&mut self) -> Result<bool, String> {
        confirm_staged(&self.platform)
    }

    fn revert(&mut self) -> bool {
        revert_staged(&self.platform)
    }

    fn staged(&self) -> Option<StagedInfo> {
        staged_info()
    }
}

// ---------------------------------------------------------------------
// api::Store and api::Rng
// ---------------------------------------------------------------------

/// NVS through the API's narrow view of it (ADR component 10).
pub struct StoreApi(pub Arc<Platform>);

impl ApiStore for StoreApi {
    fn load_secrets(&mut self) -> Secrets {
        match self.0.store.lock() {
            Ok(mut store) => store.load_secrets(),
            Err(_) => Secrets::default(),
        }
    }

    fn save_secrets(&mut self, secrets: &Secrets) -> Result<(), String> {
        let mut store = self.0.store.lock().map_err(|_| "the store is locked")?;
        store.save_secrets(secrets).map_err(|e| e.to_string())
    }

    fn save_section(&mut self, section: Section, json: &str) -> Result<(), String> {
        let mut store = self.0.store.lock().map_err(|_| "the store is locked")?;
        store
            .set_str(granite_core::config::CONFIG_NAMESPACE, section.key(), json)
            .map_err(|e| e.to_string())
    }
}

/// The hardware RNG.
#[derive(Debug, Default)]
pub struct EspRng;

impl Rng for EspRng {
    fn fill(&mut self, out: &mut [u8]) {
        if out.is_empty() {
            return;
        }
        unsafe { esp_idf_svc::sys::esp_fill_random(out.as_mut_ptr().cast(), out.len()) };
    }
}

// ---------------------------------------------------------------------
// The context
// ---------------------------------------------------------------------

/// Build the context the HTTPS server runs on.
///
/// The certificate and its key come out of the `secrets` namespace (or
/// were generated on this boot); the ports are the ADR's 443 and 80.
pub fn http_ctx(platform: &Arc<Platform>) -> HttpCtx {
    HttpCtx {
        config: Arc::clone(&platform.config),
        observed: Arc::clone(&platform.observed),
        auth: HttpCtx::new_auth(&platform.boot_id),
        store: Arc::new(Mutex::new(StoreApi(Arc::clone(platform)))),
        platform: Arc::new(Mutex::new(PlatformApi(Arc::clone(platform)))),
        identity: Arc::new(Mutex::new(IdentityApi(Arc::clone(platform)))),
        net: Arc::new(Mutex::new(NetControlApi::new(Arc::clone(platform)))),
        ota: Arc::new(Mutex::new(ota::OtaWriter::new())),
        rng: Arc::new(Mutex::new(EspRng)),
        commands: Arc::clone(&platform.commands),
        events: Arc::clone(&platform.events),
        cert_pem: platform.identity.cert_pem.clone(),
        key_pem: platform.identity.key_pem.clone(),
        https_port: HTTPS_PORT,
        http_port: HTTP_PORT,
    }
}

/// The command channel every transport shares. Re-exported so `main.rs`
/// does not have to reach into `http`.
pub type Commands = Arc<CommandChannel>;
