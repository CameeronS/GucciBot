//! The bots as `guccibot-homes` has them: a seat for each device, and what it can ask for by name. The app has its own
//! window go through here too, so a command does the same wherever its bots live.

use std::sync::Arc;

use futures_util::{
    FutureExt,
    future::{BoxFuture, ready},
};
use guccibot_core::{
    question::Picked,
    vault::{Auth, Secret, SecretName},
};
use guccibot_homes::{Engine, File, Hears, Outcome, Picture, Say, Tell};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    bot::{Attachment, Change, DeviceId, Home, Seat, Senses},
    notion::{self, Access, Mode},
    usage, vault,
    view::AskId,
};

const NOT_KNOWN: &str = "This version of GucciBot can’t do that.";
const NOT_WHOLE: &str = "Something was missing in what the page sent. Try again.";

impl Engine for Home {
    /// The device has its own microphone, speakers and keys, so all it lends the home is the clipboard.
    fn sit(&self, device: &str, tell: Tell) -> Box<dyn guccibot_homes::Seat> {
        let copies = tell.clone();
        let copy = Arc::new(move |text| {
            copies(guccibot_homes::Change::copy(text)?);
            Ok(())
        });
        let hear = move |change| {
            tell(match change {
                Change::View(_) => guccibot_homes::Change::View,
                Change::Open(address) => guccibot_homes::Change::Open(address),
                Change::Front => guccibot_homes::Change::Front,
                Change::Alert => guccibot_homes::Change::Alert,
                // Those are about sound, and the link says itself when the home ends.
                Change::Level(_) | Change::Heard => return,
                #[cfg(feature = "direct")]
                Change::Quit => return,
            });
        };
        Box::new(Home::sit(self, DeviceId::Linked(device.into()), Senses { copy, ..Senses::none() }, hear))
    }

    fn keep_only(&self, devices: &[String]) {
        Home::keep_only(self, devices.to_vec());
    }

    #[cfg(feature = "direct")]
    fn step(&self, step: guccibot_homes::moving::Step) -> BoxFuture<'static, Outcome> {
        self.move_step(step).boxed()
    }
}

impl guccibot_homes::Seat for Seat {
    fn view(&self) -> Value {
        serde_json::to_value(Seat::view(self)).expect("a view is JSON")
    }

    fn act(&self, act: Value) -> BoxFuture<'static, Outcome<()>> {
        match given(act) {
            Ok(act) => self.act_and_tell(act).boxed(),
            Err(why) => ready(Err(why)).boxed(),
        }
    }

    fn ask(&self, what: &str, with: Value) -> BoxFuture<'static, Outcome> {
        // What the seat has to do is given to it right away, so that it's done in the order it was asked for.
        self.answer(what, with).unwrap_or_else(|why| ready(Err(why)).boxed())
    }

    fn bytes(&self, what: &str, id: &str) -> Option<Picture> {
        let (kind, data) = match what {
            "image" => self.image(id)?,
            "icon" => ("image/png", self.icon(id)?),
            _ => return None,
        };
        Some(Picture { kind: kind.into(), data })
    }

    fn take(&self, what: &str, with: Value, file: File) -> BoxFuture<'static, Outcome> {
        self.receive(what, with, file).unwrap_or_else(|why| ready(Err(why)).boxed())
    }

    fn speech(&self, say: Say) -> Option<Hears> {
        Some(Seat::speech(self, say))
    }
}

type Work = Outcome<BoxFuture<'static, Outcome>>;

impl Seat {
    fn answer(&self, what: &str, with: Value) -> Work {
        let field = |name: &str| with[name].clone();
        let bot = || given::<String>(field("bot"));
        let name = || given::<SecretName>(field("name"));
        let asked = || given::<AskId>(field("id"));
        let vault = self.vault().clone();
        Ok(match what {
            "answer_question" => done(self.answer_question(asked()?, given::<Option<Picked>>(field("picked"))?)),
            "answer_secret" => {
                let value = given::<Option<String>>(field("value"))?.map(Secret::new);
                done(self.answer_secret(asked()?, value))
            }
            "bot_notes" => done(self.notes(bot()?)),
            "import_bundle" => done(self.import_bundle(given(field("json"))?)),
            "round_skills" => {
                let (seat, runner) = (self.clone(), given::<Option<String>>(field("runner"))?);
                done(async move {
                    Ok(match runner {
                        Some(runner) => seat.skills_with(runner).await,
                        None => seat.round_skills().await,
                    })
                })
            }
            "set_skill" => done(self.set_skill(bot()?, given(field("name"))?, given(field("on"))?)),
            "skill_connections" => done(self.skill_connections(bot()?)),
            "usage" => {
                let t3_home = self.t3_home().to_owned();
                done(async move { usage::reports(&t3_home).await.map_err(String::from) })
            }

            "notion_cancel" => done(async {
                notion::cancel();
                Ok(())
            }),
            "notion_connect" => done(self.connect_notion(bot()?, given(field("mode"))?, given(field("token"))?)),
            "notion_connections" => {
                let bots = self.bots();
                done(notion::connections(bots))
            }

            "vault_names" => away(move || vault.names()),
            "save_secret" => {
                let (name, value) = (name()?, Secret::new(given(field("value"))?));
                away(move || {
                    vault.save(&name, &value)?;
                    log::info!("Saved the secret {name} in the Vault");
                    vault.names()
                })
            }
            "forget_secret" => {
                let name = name()?;
                away(move || {
                    vault.forget(&name)?;
                    log::info!("Forgot the secret {name}");
                    vault.names()
                })
            }
            "vault_links" => {
                let bot = self.selected(bot()?)?.bot;
                away(move || vault.linked(&bot))
            }
            "set_vault_link" => {
                let Selected { bot, is_on_team } = self.selected(bot()?)?;
                let (name, linked) = (name()?, given(field("linked"))?);
                if linked && is_on_team {
                    return Err("Only private bots can link secrets.".into());
                }
                away(move || {
                    vault.set_link(&bot, &name, linked)?;
                    vault.linked(&bot)
                })
            }
            "vault_grants" => {
                let bot = self.selected(bot()?)?.bot;
                away(move || vault.grants(&bot))
            }
            "grant_destination" => {
                let Selected { bot, is_on_team } = self.selected(bot()?)?;
                let (name, url, auth) = (name()?, given::<String>(field("url"))?, given::<Auth>(field("auth"))?);
                if !is_on_team {
                    return Err("For a private bot, link the secret in Bot settings → Vault.".into());
                }
                away(move || {
                    vault.grant(&bot, name, url, auth)?;
                    vault.grants(&bot)
                })
            }
            "revoke_destination" => {
                let (bot, id) = (self.selected(bot()?)?.bot, given::<String>(field("id"))?);
                away(move || {
                    vault.revoke(&bot, &id)?;
                    vault.grants(&bot)
                })
            }
            _ => return Err(NOT_KNOWN.into()),
        })
    }

    fn receive(&self, what: &str, with: Value, file: File) -> Work {
        let bot = || given::<String>(with["bot"].clone());
        Ok(match what {
            "paste_image" => {
                let added = self.attach(vec![Attachment { name: file.name, data: file.data.to_vec() }]);
                done(added.map(Ok))
            }
            "pick_icon" => done(self.choose_icon(bot()?, file.data.to_vec())),
            // A skill has the name of its folder, which a file doesn't say.
            "import_skill" => {
                let body = String::from_utf8(file.data.to_vec()).map_err(|_| "That skill isn’t a text file.")?;
                done(self.import_skill(bot()?, given(with["name"].clone())?, body))
            }
            _ => return Err(NOT_KNOWN.into()),
        })
    }

    fn bots(&self) -> Vec<String> {
        Seat::view(self).roster.bots().iter().map(|bot| bot.id.clone()).collect()
    }

    /// Only for a bot that's there.
    fn connect_notion(&self, bot: String, mode: Mode, token: Option<String>) -> impl Future<Output = Outcome<Access>> + use<> {
        let seat = self.clone();
        async move {
            let check = |bot: &str| match Seat::view(&seat).roster.get(bot) {
                Some(_) => Ok(()),
                None => Err("That bot is gone.".to_string()),
            };
            notion::connect(bot, mode, token, check).await
        }
    }

    /// Settings are open for this bot, and what it may use is kept on this computer.
    fn selected(&self, bot: String) -> Outcome<Selected> {
        let view = Seat::view(self);
        let current = view.roster.current();
        if current.id != bot {
            return Err("Open that bot’s chat first.".into());
        }
        let is_on_team = view.roster.group_of(&bot).is_some_and(|group| group.is_team);
        Ok(Selected { bot, is_on_team })
    }
}

struct Selected {
    bot: String,
    is_on_team: bool,
}

fn given<T: DeserializeOwned>(value: Value) -> Outcome<T> {
    // Without a word of what it was, as it may be a secret.
    serde_json::from_value(value).map_err(|_| NOT_WHOLE.into())
}

fn done<T: Serialize>(work: impl Future<Output = Outcome<T>> + Send + 'static) -> BoxFuture<'static, Outcome> {
    work.map(|outcome| outcome.and_then(|it| serde_json::to_value(it).map_err(|error| error.to_string()))).boxed()
}

/// On a thread of its own, as the system may ask the user something before it opens the Vault.
fn away<T: Serialize + Send + 'static>(work: impl FnOnce() -> Outcome<T> + Send + 'static) -> BoxFuture<'static, Outcome> {
    done(async { tokio::task::spawn_blocking(work).await.map_err(|_| vault::FAILED.to_string())? })
}
