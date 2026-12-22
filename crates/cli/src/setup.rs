//! `wot setup` (alias `wot onboard`): the first-run wizard. Every step is skippable with Enter.
//! The desktop app runs the same steps; both record `onboarded` in `settings.json`.

use std::io::IsTerminal;

use anyhow::{Context, Result, bail};
use wot_client::{Client, ClientError};
use wot_core::credentials::{self as creds, CredentialStore, OPENCODE_GO, OPENCODE_KEY_ENV};
use wot_core::llm::agents::{self, AgentInfo};
use wot_core::settings::{ModelProvider, Settings, SettingsStore};
use wot_protocol::{BotId, Op};

use crate::{auth, daemon_ctl, ui};

/// `[a-z0-9][a-z0-9_-]{0,31}`, the daemon's wot-name rule.
fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn persona(name: &str, about: &str) -> String {
    let about = about.trim();
    let about = if about.is_empty() {
        "A dependable all-around teammate for everyday tasks, writing, research, and code. Keep replies clear, direct, and easy to follow, and check your work before sharing it."
    } else {
        about
    };
    format!("# {name}\n\n{about}\n")
}

fn has_key() -> bool {
    creds::resolve(
        &CredentialStore::default_location(),
        OPENCODE_GO,
        OPENCODE_KEY_ENV,
    )
    .ok()
    .flatten()
    .is_some()
}

fn bot_exists_at(bots_dir: &std::path::Path, name: &str) -> bool {
    valid_name(name) && bots_dir.join(name).join("AGENTS.md").is_file()
}

/// A wot other than the built-in `default` exists.
fn has_user_wots() -> bool {
    std::fs::read_dir(wot_core::paths::bots_dir()).is_ok_and(|d| {
        d.flatten()
            .any(|e| e.file_name() != "default" && e.path().join("AGENTS.md").is_file())
    })
}

fn initial_default_bot(settings: &Settings, bots_dir: &std::path::Path) -> String {
    settings
        .default_bot
        .as_deref()
        .filter(|b| bot_exists_at(bots_dir, b))
        .unwrap_or("default")
        .to_owned()
}

fn provider_hint(a: &AgentInfo) -> String {
    match (&a.version, a.detail.is_empty()) {
        (Some(v), false) => format!("v{v} · {}", a.detail),
        (Some(v), true) => format!("v{v} · uses your CLI sign-in"),
        (None, false) => a.detail.clone(),
        (None, true) => "uses your CLI sign-in".to_owned(),
    }
}

/// Whether the wizard should run (see `Settings::needs_onboarding` for the rule).
pub fn needed() -> bool {
    SettingsStore::default_location()
        .load()
        .map(|s| s.needs_onboarding(has_key(), has_user_wots()))
        .unwrap_or(false)
}

/// On a terminal, offer the wizard on a fresh install; scripts are never prompted.
pub async fn offer() -> Result<()> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() || !needed() {
        return Ok(());
    }
    if cliclack::confirm("sheys-wot isn't set up yet. Run the setup wizard now?")
        .initial_value(true)
        .interact()?
    {
        setup().await?;
    }
    Ok(())
}

async fn ack(client: &mut Client, op: Op) -> Result<()> {
    match client.request(op).await {
        Ok(_) => Ok(()),
        Err(ClientError::Server { message, .. }) => bail!("{message}"),
        Err(e) => Err(e.into()),
    }
}

pub async fn setup() -> Result<()> {
    if !std::io::stdin().is_terminal() {
        bail!("`wot setup` is interactive; use `wot login --key-stdin` in scripts");
    }
    let settings = SettingsStore::default_location();
    let initial = settings.load()?;
    let bots_dir = wot_core::paths::bots_dir();
    cliclack::intro(ui::bold(" sheys-wot · setup "))?;
    cliclack::log::remark("Press Enter to skip any step; change everything later in Settings.")?;

    // 1. Model provider (API key or installed agent CLI).
    cliclack::log::step("1/5  Model provider")?;
    let ready_agents: Vec<AgentInfo> = agents::probe_all(&initial)
        .await
        .into_iter()
        .filter(|a| a.ready)
        .collect();
    let current_provider = initial.provider_kind();
    if !ready_agents.is_empty() || current_provider != ModelProvider::Api {
        let mut prompt = cliclack::select("Choose how your wots think").item(
            "api".to_owned(),
            "OpenCode Go API".to_owned(),
            if has_key() {
                "already signed in".to_owned()
            } else {
                "paste an API key".to_owned()
            },
        );
        for a in &ready_agents {
            prompt = prompt.item(a.id.to_owned(), a.name.to_owned(), provider_hint(a));
        }
        prompt = prompt.item(
            "skip".to_owned(),
            "Skip for now".to_owned(),
            "set up later with `wot login` or `wot provider`".to_owned(),
        );
        let initial_choice = if ready_agents
            .iter()
            .any(|a| a.id == current_provider.as_str())
        {
            current_provider.as_str().to_owned()
        } else {
            "api".to_owned()
        };
        let choice = prompt.initial_value(initial_choice).interact()?;
        match choice.as_str() {
            "skip" => {}
            "api" => {
                settings.set_provider(ModelProvider::Api)?;
                if has_key() {
                    cliclack::log::success("Using your OpenCode Go API key.")?;
                } else if cliclack::confirm("Sign in with your OpenCode Go key now?")
                    .initial_value(true)
                    .interact()?
                    && let Err(e) = auth::login(auth::LoginArgs::interactive()).await
                {
                    cliclack::log::warning(format!(
                        "Not signed in: {e:#} (run `wot login` later)"
                    ))?;
                }
            }
            id => {
                let prov = ModelProvider::parse(id);
                settings.set_provider(prov)?;
                let label = prov.label();
                cliclack::log::success(format!("Using {label}."))?;
            }
        }
    } else if has_key() {
        cliclack::log::success("Already signed in to OpenCode Go.")?;
    } else if cliclack::confirm("Sign in with an OpenCode Go API key now?")
        .initial_value(true)
        .interact()?
        && let Err(e) = auth::login(auth::LoginArgs::interactive()).await
    {
        cliclack::log::warning(format!("Not signed in: {e:#} (run `wot login` later)"))?;
    }

    // 2. Default wot.
    cliclack::log::step("2/5  Your default wot")?;
    let default_name = initial_default_bot(&initial, &bots_dir);
    let name: String = cliclack::input("Name (Enter keeps the current default)")
        .default_input(&default_name)
        .validate(|s: &String| {
            if valid_name(s.trim()) {
                Ok(())
            } else {
                Err("lowercase letters, digits, - or _ (max 32)")
            }
        })
        .interact()?;
    let name = name.trim().to_owned();
    let about: String =
        cliclack::input("What should it be like? (one line, Enter to keep/use the default)")
            .required(false)
            .interact()?;
    let mut client = daemon_ctl::connect_or_start().await?;
    if bot_exists_at(&bots_dir, &name) {
        if !about.trim().is_empty() {
            ack(
                &mut client,
                Op::UpdateBot {
                    bot: BotId(name.clone()),
                    agents_md: persona(&name, &about),
                },
            )
            .await
            .context("saving the persona")?;
        } else if name != "default" {
            cliclack::log::info(format!("@{name} already exists; keeping its persona."))?;
        }
    } else {
        ack(
            &mut client,
            Op::CreateBot {
                name: name.clone(),
                agents_md: persona(&name, &about),
            },
        )
        .await
        .context("creating the wot")?;
    }
    ack(
        &mut client,
        Op::SetDefaultBot {
            bot: Some(BotId(name.clone())),
        },
    )
    .await
    .context("choosing the default wot")?;
    cliclack::log::success(format!("Quick chats open with @{name}."))?;

    // 3. Model and effort.
    cliclack::log::step("3/5  Default model and thinking effort")?;
    let loaded = settings.load()?;
    let provider = loaded.provider_kind();
    if provider == ModelProvider::Api && !has_key() {
        cliclack::log::remark(
            "Sign in first (`wot login`) or choose an installed agent (`wot provider`), then run `wot models`.",
        )?;
    } else if cliclack::confirm(format!("Pick a default {} model now?", provider.label()))
        .initial_value(false)
        .interact()?
        && let Err(e) = auth::choose_model().await
    {
        cliclack::log::warning(format!("Skipped: {e:#} (run `wot models` later)"))?;
    }

    // 4. Global prompt.
    cliclack::log::step("4/5  Global prompt")?;
    if let Some(existing) = loaded
        .global_prompt
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        cliclack::log::remark(format!("Current: {existing}"))?;
    }
    let global: String =
        cliclack::input("Instructions every wot should follow (Enter to keep/skip)")
            .required(false)
            .interact()?;
    if !global.trim().is_empty() {
        settings.set_global_prompt(Some(&global))?;
    }

    // 5. Passive learning.
    cliclack::log::step("5/5  Background learning")?;
    let passive = cliclack::confirm("Let wots learn skills and memories in the background?")
        .initial_value(loaded.passive_enabled())
        .interact()?;
    settings.set_passive_learning(passive)?;

    settings.set_onboarded(true)?;
    cliclack::outro(format!(
        "All set (default wot: @{name}). Try: wot chat \"say hello\""
    ))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_daemon_rule() {
        for ok in ["a", "default", "my-bot_2", "1x"] {
            assert!(valid_name(ok), "{ok}");
        }
        for bad in ["", "-a", "A", "a b", "a.b"] {
            assert!(!valid_name(bad), "{bad}");
        }
        assert!(!valid_name(&"a".repeat(33)));
    }

    #[test]
    fn persona_falls_back_to_a_starter() {
        assert!(persona("x", "").starts_with("# x\n\nA dependable"));
        assert_eq!(persona("x", "  Terse.  "), "# x\n\nTerse.\n");
    }

    #[test]
    fn bot_existence_requires_persona_file_and_initial_default_falls_back() {
        let dir = std::env::temp_dir().join(format!("wot-setup-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("empty-dir")).unwrap();
        std::fs::create_dir_all(dir.join("scout")).unwrap();
        std::fs::write(dir.join("scout").join("AGENTS.md"), "# scout\n").unwrap();

        assert!(!bot_exists_at(&dir, "empty-dir"));
        assert!(bot_exists_at(&dir, "scout"));

        let s_scout = Settings {
            default_bot: Some("scout".into()),
            ..Settings::default()
        };
        assert_eq!(initial_default_bot(&s_scout, &dir), "scout");

        let s_missing = Settings {
            default_bot: Some("empty-dir".into()),
            ..Settings::default()
        };
        assert_eq!(initial_default_bot(&s_missing, &dir), "default");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
