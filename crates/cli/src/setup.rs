//! `wot setup` (alias `wot onboard`): the first-run wizard. Every step is skippable with Enter.
//! The desktop app runs the same steps; both record `onboarded` in `settings.json`.

use std::io::IsTerminal;

use anyhow::{Context, Result, bail};
use wot_client::{Client, ClientError};
use wot_core::credentials::{self as creds, CredentialStore, OPENCODE_GO, OPENCODE_KEY_ENV};
use wot_core::llm::agents::{self, AgentInfo};
use wot_core::settings::{ModelProvider, SettingsStore};
use wot_protocol::{Op, ServerMessage};

use crate::{auth, daemon_ctl, ui};

/// The daemon's display-name rule (`Op::SetBotName`): any text up to 40 characters.
fn valid_display_name(name: &str) -> bool {
    let name = name.trim();
    name.chars().count() <= 40 && !name.chars().any(char::is_control)
}

/// What naming the default wot changes: the display name to set, if it differs, and the
/// persona to write, if any. Naming never creates a wot.
fn naming_ops(bot: &wot_protocol::BotInfo, name: &str, about: &str) -> Vec<Op> {
    let id = &bot.id.0;
    let shown = bot.display_name.as_deref().unwrap_or(id);
    let name = match name.trim() {
        "" => shown,
        n => n,
    };
    let mut ops = Vec::new();
    if name != shown {
        ops.push(Op::SetBotName {
            bot: bot.id.clone(),
            name: (name != id).then(|| name.to_owned()),
        });
    }
    // A description rewrites the persona; a rename alone only refreshes an untouched starter.
    let untouched = bot.agents_md == persona(id, "") || bot.agents_md == persona(shown, "");
    if !about.trim().is_empty() || (name != shown && untouched) {
        ops.push(Op::UpdateBot {
            bot: bot.id.clone(),
            agents_md: persona(name, about),
        });
    }
    ops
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

/// A wot other than the built-in `default` exists.
fn has_user_wots() -> bool {
    std::fs::read_dir(wot_core::paths::bots_dir()).is_ok_and(|d| {
        d.flatten()
            .any(|e| e.file_name() != "default" && e.path().join("AGENTS.md").is_file())
    })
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
    let mut client = daemon_ctl::connect_or_start().await?;
    let ServerMessage::Bots { bots, .. } = client.request(Op::ListBots).await? else {
        bail!("unexpected reply from the daemon");
    };
    let bot = bots
        .into_iter()
        .find(|b| b.is_default)
        .context("the daemon reported no default wot")?;
    let shown = bot.display_name.clone().unwrap_or_else(|| bot.id.0.clone());
    let name: String = cliclack::input("Name (Enter keeps the current one)")
        .default_input(&shown)
        .validate(|s: &String| {
            if valid_display_name(s) {
                Ok(())
            } else {
                Err("up to 40 characters, no control characters")
            }
        })
        .interact()?;
    let about: String =
        cliclack::input("What should it be like? (one line, Enter to keep/use the default)")
            .required(false)
            .interact()?;
    for op in naming_ops(&bot, &name, &about) {
        ack(&mut client, op).await.context("saving your wot")?;
    }
    let name = match name.trim() {
        "" => shown,
        n => n.to_owned(),
    };
    let id = bot.id.0;
    cliclack::log::success(format!("Quick chats open with {name} (@{id})."))?;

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
        "All set (default wot: {name}). Try: wot chat \"say hello\""
    ))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persona_falls_back_to_a_starter() {
        assert!(persona("x", "").starts_with("# x\n\nA dependable"));
        assert_eq!(persona("x", "  Terse.  "), "# x\n\nTerse.\n");
    }

    #[test]
    fn naming_the_default_wot_never_creates_one() {
        let bot = wot_protocol::BotInfo {
            id: wot_protocol::BotId("default".into()),
            model_role_default: String::new(),
            agents_md: persona("default", ""),
            skill_count: 0,
            is_default: true,
            appearance: None,
            display_name: None,
        };
        assert!(naming_ops(&bot, "default", "").is_empty());
        let ops = naming_ops(&bot, " Jarvis 🤖 ", "");
        assert!(matches!(&ops[..], [
            Op::SetBotName { name: Some(n), .. },
            Op::UpdateBot { agents_md, .. },
        ] if n == "Jarvis 🤖" && agents_md.starts_with("# Jarvis 🤖\n")));
        let custom = wot_protocol::BotInfo {
            agents_md: "mine".into(),
            ..bot
        };
        assert!(matches!(
            &naming_ops(&custom, "Jarvis", "")[..],
            [Op::SetBotName { .. }]
        ));
        assert!(valid_display_name(&"é".repeat(40)));
        assert!(!valid_display_name(&"x".repeat(41)));
    }
}
