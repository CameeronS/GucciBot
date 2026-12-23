//! Takes in the bots of another home, once all of it is here.
//!
//! The files come first. Nobody looks at them until the settings know the bots, which one save does for all of them. When
//! anything fails before that, everything is as it was. Nothing of a bot that lives here is ever overwritten.

use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, OpenOptions},
    io::{self, Write},
    mem,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use base64::{Engine, prelude::BASE64_STANDARD};
use guccibot_core::{
    brain::user_words,
    direct::threads::Direct,
    handoff::Kept,
    lasting,
    notes::{Note, Notebook},
    orders::Service,
    replies::Replies,
    roster::{ArchivedChat, FIRST_ID, ORIGINAL_NAME, Profile, Roster},
};
use guccibot_homes::{
    Outcome,
    moving::{Opened, Packed},
};
use unicode_segmentation::UnicodeSegmentation;

use super::{
    super::{
        DEFAULT_VOICE, archive, bots::tidy, copies::LivesOn, direct::Parked, history::reports, icon, seats::Here,
        skills::Library, write_whole,
    },
    Arrived, Bots, FAILED, GOING, Moves, STARTING, Setup, Start, State, catch_up, elsewhere, is_busy, keep_last,
    pack::{MOST, Package, Traveller, VERSION, hash, if_there},
};

/// How many letters a bot's name can have.
const NAME: usize = 30;
/// How long a whole package waits for the rest of its move.
const KEPT: Duration = Duration::from_hours(7 * 24);

/// What the user reads when the disk doesn't take it.
fn unsaved(error: io::Error) -> String {
    match error.kind() {
        io::ErrorKind::StorageFull => "There isn’t enough space for your bots on the new home.".into(),
        _ => format!("The new home couldn’t save your bots: {error}"),
    }
}

/// From a move that ended halfway. A whole one may still be waiting for a home that's out of reach. If that takes days, the
/// bots go on where they were.
fn is_left_over(file: &Path) -> bool {
    let is_old = || fs::metadata(file).and_then(|it| it.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age > KEPT));
    file.extension().is_some_and(|kind| kind == "part") || is_old()
}

impl Setup {
    /// Adds this to what's here. The last piece can come twice, as nobody knows whether it arrived when the line broke.
    pub(super) fn write_part(&self, id: &str, at: usize, text: &str) -> Outcome<()> {
        let part = self.moving(id, "part")?;
        if at + text.len() > MOST {
            return Err("That’s too big to move.".into());
        }
        if at == 0 {
            let folder = part.parent().expect("it's in a folder");
            let old = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
            old.filter(|file| is_left_over(file)).for_each(|file| _ = fs::remove_file(file));
            return fs::create_dir_all(folder).and_then(|()| fs::write(&part, text)).map_err(unsaved);
        }
        let size = fs::metadata(&part).map_or(0, |file| file.len() as usize);
        if size == at + text.len() {
            return Ok(());
        }
        // Half a piece may be there when the disk was full.
        if size < at {
            return Err("Something got lost on the way. Try again.".into());
        }
        let append = || {
            let mut file = OpenOptions::new().append(true).open(&part)?;
            file.set_len(at as u64)?;
            file.write_all(text.as_bytes())
        };
        append().map_err(unsaved)
    }
}

/// Keeps the package for good, once it's sure that it's whole and can be used.
pub fn save(file: &Path, part: &Path, packed: &Packed) -> Outcome<()> {
    if fs::read(file).is_ok_and(|data| hash(&data) == packed.hash) {
        return Ok(());
    }
    let data = fs::read(part).map_err(|_| "Your bots didn’t arrive. Try again.")?;
    if data.len() != packed.size || hash(&data) != packed.hash {
        return Err("Your bots didn’t arrive whole. Try again.".into());
    }
    read(&data)?;
    lasting::settle(part).and_then(|()| fs::rename(part, file)).map_err(unsaved)?;
    lasting::settle_name(file);
    Ok(())
}

fn read(data: &[u8]) -> Outcome<Package> {
    let package: Package = serde_json::from_slice(data).map_err(|error| {
        log::warn!("The bots from another home can't be read: {error}");
        "The new home can’t read your bots. Update GucciBot on both computers, then try again."
    })?;
    // They become the names of files.
    let is_name = |id: &str| !id.is_empty() && id != FIRST_ID && Path::new(id).file_name() == Some(id.as_ref());
    if package.version != VERSION || !package.bots.iter().all(|bot| is_name(&bot.profile.id)) {
        return Err("The new home can’t read your bots. Update GucciBot on both computers, then try again.".into());
    }
    Ok(package)
}

/// What becomes of a bot here.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    New,
    /// There's a copy of it here, which it takes the place of.
    Copy,
    /// It lives here already.
    Here,
}

struct Arrival {
    id: String,
    place: Place,
    bot: Traveller,
    /// When it left here, if it did.
    left_at: Option<i64>,
    /// The user has started over since, so the copy's chat isn't part of the bot's any more.
    has_started_over: bool,
}

/// What was here before, so that it can be here again.
#[derive(Default)]
struct Undo {
    files: Vec<(PathBuf, Option<Vec<u8>>)>,
    conversations: Vec<String>,
}

impl Undo {
    /// Writes this file, or removes it when there's nothing to go in.
    fn put(&mut self, file: PathBuf, data: Option<&[u8]>) -> io::Result<()> {
        let before = if_there(fs::read(&file))?;
        if before.as_deref() == data {
            return Ok(());
        }
        self.files.push((file.clone(), before));
        match data {
            Some(data) => lasting::write(&file, data),
            None => fs::remove_file(&file),
        }
    }

    fn undo(self, direct: &Direct) {
        for (file, before) in self.files.into_iter().rev() {
            let undone = match before {
                Some(data) => write_whole(&file, &data),
                None => if_there(fs::remove_file(&file)).map(drop),
            };
            if let Err(error) = undone {
                log::warn!("Couldn't put {} back: {error}", file.display());
            }
        }
        self.conversations.iter().for_each(|id| direct.forget_thread(id));
    }
}

struct Before {
    roster: Roster,
    lives_on: LivesOn,
    replies: BTreeMap<String, Replies>,
    icons: Vec<(String, u64)>,
    skills: Library,
    parked: Parked,
    moves: Moves,
    withheld: Vec<(Service, String, bool)>,
}

impl State {
    fn before(&self, arrivals: &[Arrival]) -> Before {
        let mail = |bot: &Arrival| Service::ALL.map(|service| (service, bot.id.clone(), self.may_use_mail(service, &bot.id)));
        Before {
            roster: self.view.roster.clone(),
            lives_on: self.view.lives_on.clone(),
            replies: self.view.replies.clone(),
            icons: self.view.icons.clone(),
            skills: self.skills.clone(),
            parked: self.parked.clone(),
            moves: self.moves.clone(),
            withheld: arrivals.iter().flat_map(mail).collect(),
        }
    }

    fn go_back(&mut self, before: Before) {
        (self.view.roster, self.view.lives_on, self.view.replies) = (before.roster, before.lives_on, before.replies);
        (self.view.icons, self.skills, self.parked, self.moves) = (before.icons, before.skills, before.parked, before.moves);
        before.withheld.iter().for_each(|(service, bot, on)| self.let_use_mail(*service, bot, *on));
    }

    /// Which bot here this one is. Every home has a first bot, so that one goes by another id elsewhere.
    fn known_as(&mut self, bot: &Traveller) -> String {
        let id = &bot.profile.id;
        if self.moves.first_as.contains(id) {
            return FIRST_ID.into();
        }
        // GucciBot up to 0.9.8 made copies of the first bot too, under the id it has everywhere.
        let copy = self.view.roster.get(FIRST_ID).filter(|first| self.view.lives_on.contains_key(&first.id));
        if bot.is_first && self.view.roster.get(id).is_none() && copy.is_some_and(|copy| copy.name == bot.profile.name) {
            self.moves.first_as.insert(0, id.clone());
            return FIRST_ID.into();
        }
        id.clone()
    }

    fn is_own_t3_thread(&self, bot: &str, thread: &str) -> bool {
        self.thread_in_t3_code(bot).is_some_and(|own| own.id == thread)
    }

    /// The bot as it will be here, with its own name and in the conversations it had here.
    fn settled(&self, arrival: &Arrival, package: &Package, leaving: &[&str]) -> Profile {
        let Arrival { id, bot, has_started_over, .. } = arrival;
        let (runner, current) = (self.view.agents.runner, self.view.roster.current());
        let mut new = Profile { id: id.clone(), ..bot.profile.clone() };
        new.name = own_name(&self.view.roster, &new.name, leaving);
        new.model = bot.models.get(&runner).cloned();
        if package.computer != self.view.agents.computer {
            new.computer = new.computer.or(Some(package.computer));
        }
        if package.speed != self.view.speed {
            new.speed = new.speed.or(Some(package.speed));
        }
        new.rounds.iter_mut().for_each(|round| catch_up(round, package.at));
        let Some(copy) = self.view.roster.get(id) else {
            new.model = new.model.or(current.model.clone());
            return new;
        };
        new.model = new.model.or(copy.model.clone());
        new.last_activity_at = new.last_activity_at.max(copy.last_activity_at);
        add_archives(&mut new.archived_chats, &copy.archived_chats);
        for round in &mut new.rounds {
            round.thread = copy.rounds.iter().find(|known| known.id == round.id).and_then(|known| known.thread.clone());
        }
        if !has_started_over {
            let Profile { thread, taught, told_rules, placed, shown, .. } = copy.clone();
            (new.thread, new.taught, new.told_rules, new.placed, new.shown) = (thread, taught, told_rules, placed, shown);
        }
        new
    }

    /// Puts the bots in, all at once.
    fn put_in(&mut self, arrivals: &[Arrival], package: &Package, making_way: Option<&str>) {
        let came: Vec<_> = arrivals.iter().filter(|it| it.place != Place::Here).collect();
        for Arrival { id, bot, .. } in arrivals.iter().filter(|it| it.place == Place::Here) {
            if let Some(own) = self.view.roster.get_mut(id) {
                add_archives(&mut own.archived_chats, &bot.profile.archived_chats);
            }
        }
        // The names of the copies are free too.
        let mut leaving: Vec<_> = came.iter().map(|it| it.id.as_str()).chain(making_way).collect();
        for arrival in &came {
            let Arrival { id, bot, .. } = arrival;
            let profile = self.settled(arrival, package, &leaving);
            leaving.retain(|it| it != id);
            let group = package.groups.iter().find(|group| Some(&group.id) == profile.group.as_ref()).cloned();
            let old_group = self.view.roster.get(id).and_then(|copy| copy.group.clone());
            let last_activity_at = profile.last_activity_at;
            self.view.roster.take_in(profile, group);
            self.view.roster.drop_empty_team(old_group.as_deref());
            self.view.lives_on.remove(id);
            self.view.replies.entry(id.clone()).or_default().unite(bot.replies.clone());
            if arrival.has_started_over {
                self.parked.forget(id);
            }
            for (runner, model) in bot.models.iter().filter(|(runner, _)| **runner != self.view.agents.runner) {
                self.parked.choose_model(*runner, id, model.clone(), last_activity_at);
            }
            Service::ALL.iter().for_each(|service| self.let_use_mail(*service, id, !bot.withheld.contains(service)));
            self.view.icons.retain(|(bot, _)| bot != id);
            self.view.icons.extend(bot.picture().map(|picture| (id.clone(), icon::mark(&picture).into())));
        }
        let ids = came.iter().map(|it| (it.bot.profile.id.clone(), it.id.clone())).collect();
        self.skills.take_in(package.skills.clone(), &ids);
        if let Some(first) = making_way {
            self.view.roster.remove(first);
        }
    }
}

impl Traveller {
    fn picture(&self) -> Option<Vec<u8>> {
        BASE64_STANDARD.decode(self.icon.as_ref()?).ok()
    }
}

/// "Waffle 2" where there's a Waffle already. The ones that are `leaving` don't count.
fn own_name(roster: &Roster, name: &str, leaving: &[&str]) -> String {
    let base = Some(tidy(name)).filter(|name| !name.is_empty()).unwrap_or_else(|| "Bot".into());
    let numbered = (2..).map(|number| {
        let number = format!(" {number}");
        let room = NAME - number.len();
        format!("{}{number}", base.graphemes(true).take(room).collect::<String>().trim_end())
    });
    let is_free = |name: &String| roster.all_named(name).all(|bot| leaving.contains(&bot.id.as_str()));
    [base.clone()].into_iter().chain(numbered).find(is_free).expect("numbers go on")
}

fn add_archives(own: &mut Vec<ArchivedChat>, others: &[ArchivedChat]) {
    for ArchivedChat { thread, title } in others {
        if own.iter().all(|known| known.thread != *thread) {
            let title = archive::own_title(own, title.clone());
            own.push(ArchivedChat { thread: thread.clone(), title });
        }
    }
}

/// The bot's notes from where it lived, and what was noted here since it left. For a copy that never lived here that's
/// all of them.
fn unite_notes(here: Vec<Note>, there: &[Note], left_at: Option<i64>) -> Vec<Note> {
    let mut all = there.to_vec();
    for note in here {
        match all.iter_mut().find(|known| known.id == note.id) {
            Some(known) if known.updated_at < note.updated_at => *known = note,
            Some(_) => {}
            None if left_at.is_none_or(|at| note.updated_at > at) => all.push(note),
            None => {}
        }
    }
    all
}

impl Bots {
    /// Has the bots live here. An error means that it can't say yet, and [`Opened::Not`] that they never will.
    pub(super) async fn open_move(self: &Rc<Self>, id: &str) -> Outcome<Opened> {
        if let Some(arrived) = self.now().moves.arrived.iter().find(|arrived| arrived.id == id) {
            return Ok(Opened::Here { missing: arrived.missing.clone() });
        }
        let file = self.setup.moving(id, "json")?;
        let package = elsewhere(move || match fs::read(&file) {
            Ok(data) => read(&data),
            Err(error) => {
                log::warn!("The bots from another home aren't here: {error}");
                Err(FAILED.into())
            }
        });
        let package = match package.await {
            Ok(package) => package,
            Err(why) => return Ok(Opened::Not { why }),
        };
        // From here on nothing waits, so nobody talks to a bot that's half here.
        if self.now().hold.is_some() {
            return Err(GOING.into());
        }
        if matches!(self.now().start, Start::Loading(_)) {
            return Err(STARTING.into());
        }
        let direct = self.now().direct.clone().ok_or(STARTING)?;
        self.install(id, package, &direct)
    }

    fn install(self: &Rc<Self>, id: &str, mut package: Package, direct: &Arc<Direct>) -> Outcome<Opened> {
        let moves = self.now().moves.clone();
        let making_way = self.fresh_first(direct);
        let arrivals: Vec<_> = mem::take(&mut package.bots).into_iter().map(|bot| self.arrival(bot, direct)).collect();
        let is_changed = |it: &&Arrival| it.place == Place::Copy;
        let mut changed = arrivals.iter().filter(is_changed).map(|it| it.id.as_str()).chain(making_way);
        if let Some(busy) = changed.find(|bot| self.now().is_busy(bot)) {
            let name = self.now().name_of(busy);
            self.change().moves = moves;
            return Err(is_busy(&name));
        }
        let mut undo = Undo::default();
        if let Err(error) = arrivals.iter().try_for_each(|arrival| self.put_files(arrival, direct, &mut undo)) {
            self.change().moves = moves;
            undo.undo(direct);
            return Ok(Opened::Not { why: unsaved(error) });
        }
        let missing = missing(&arrivals);
        let before = {
            let state = &mut *self.change();
            let before = Before { moves, ..state.before(&arrivals) };
            state.put_in(&arrivals, &package, making_way);
            keep_last(&mut state.moves.arrived, Arrived { id: id.into(), missing: missing.clone() });
            before
        };
        if let Err(error) = self.save_for_good() {
            self.change().go_back(before);
            self.refresh_policy();
            undo.undo(direct);
            return Ok(Opened::Not { why: unsaved(error) });
        }
        log::info!("{} bots from another home live here now", arrivals.len());
        self.settle_in(&arrivals, direct, making_way);
        Ok(Opened::Here { missing })
    }

    fn arrival(&self, bot: Traveller, direct: &Direct) -> Arrival {
        let state = &mut *self.state.borrow_mut();
        let id = state.known_as(&bot);
        let place = match state.view.roster.get(&id) {
            None => Place::New,
            Some(_) if state.view.lives_on.contains_key(&id) => Place::Copy,
            Some(_) => Place::Here,
        };
        let left_at = state.moves.left_at(&id);
        let has_started_over = place == Place::Copy && {
            let came: HashSet<_> = bot.conversations.iter().map(|it| it.id()).collect();
            let copy = state.view.roster.get(&id);
            let is_untouched =
                left_at.is_some_and(|at| copy.and_then(|copy| copy.last_activity_at).is_none_or(|last| last <= at));
            let own = direct.others(&self.setup.folder(&id), None);
            let own: Vec<_> = own.iter().map(|part| part.thread.as_str()).chain(state.parked.threads(&id)).collect();
            is_untouched && !own.is_empty() && !own.iter().any(|thread| came.contains(thread))
        };
        Arrival { id, place, bot, left_at, has_started_over }
    }

    /// The first bot of a home that nobody ever talked to, which isn't worth keeping next to the others.
    fn fresh_first(&self, direct: &Direct) -> Option<&'static str> {
        let state = self.now();
        let first = state.view.roster.get(FIRST_ID)?;
        let as_made = Profile {
            id: FIRST_ID.into(),
            model: first.model.clone(),
            thread: first.thread.clone(),
            taught: first.taught.clone(),
            told_rules: first.told_rules.clone(),
            ..Profile::new(ORIGINAL_NAME, DEFAULT_VOICE)
        };
        let folder = self.setup.folder(FIRST_ID);
        let is_fresh = *first == as_made
            && !state.view.lives_on.contains_key(FIRST_ID)
            && state.view.icons.iter().all(|(bot, _)| bot != FIRST_ID)
            // What T3 Code has could only be told by asking it.
            && state.thread_in_t3_code(FIRST_ID).is_none()
            && Notebook::in_folder(&folder).list().is_ok_and(|notes| notes.is_empty())
            && direct.others(&folder, None).iter().flat_map(|part| &part.messages).all(|message| {
                message.role != "user" || user_words(&message.text).is_none_or(str::is_empty)
            });
        is_fresh.then_some(FIRST_ID)
    }

    /// Everything about the bot that's in files of its own.
    fn put_files(&self, arrival: &Arrival, direct: &Direct, undo: &mut Undo) -> io::Result<()> {
        let Arrival { id, place, bot, left_at, .. } = arrival;
        let folder = self.setup.folder(id);
        for chat in &bot.archives {
            let file = self.setup.archive(id, &chat.thread);
            if !file.exists() {
                let mut chat = chat.clone();
                chat.owner.clone_from(id);
                undo.put(file, Some(&serde_json::to_vec(&chat)?))?;
            }
        }
        let is_elsewhere = |thread: &str| !self.now().is_own_t3_thread(id, thread);
        let conversations = bot.conversations.iter().filter(|it| is_elsewhere(it.id())).cloned().collect();
        undo.conversations.extend(direct.take_in(&folder, conversations)?);
        if *place == Place::Here {
            return Ok(());
        }
        undo.put(self.setup.icon(id), bot.picture().as_deref())?;

        let notes = Notebook::in_folder(&folder).list().map_err(io::Error::other)?;
        let notes = unite_notes(notes, &bot.notes, *left_at);
        if !notes.is_empty() {
            undo.put(folder.join("notes.json"), Some(&serde_json::to_vec_pretty(&notes)?))?;
        }

        let file = self.setup.reports(id);
        let here = if_there(fs::read_to_string(&file))?.unwrap_or_default();
        let all = reports::unite(&here, &bot.reports);
        if !all.starts_with(&here) {
            // It's by how far the bot has read, and that's somewhere else now.
            undo.put(self.setup.seen(id), None)?;
        }
        if !all.is_empty() {
            undo.put(file, Some(all.as_bytes()))?;
        }
        Ok(())
    }

    /// The bots live here, so whatever is still open of their copies closes.
    fn settle_in(self: &Rc<Self>, arrivals: &[Arrival], direct: &Direct, making_way: Option<&str>) {
        for Arrival { id, bot, has_started_over, .. } in arrivals.iter().filter(|it| it.place != Place::Here) {
            let mut icons = self.pictures.icons.lock().unwrap();
            icons.remove(id);
            icons.extend(bot.picture().map(|picture| (id.clone(), picture.into())));
            drop(icons);
            self.setup.forget_page(id);
            if *has_started_over {
                let came = bot.conversations.iter().map(|it| it.id().to_string()).collect();
                direct.put_away_others(&self.setup.folder(id), &came);
                let kept = self.change().kept.remove(id);
                kept.unwrap_or_else(|| Arc::new(Kept::load(self.setup.chat(id)))).clear();
            }
            self.close(id);
        }
        let newcomer = arrivals.iter().find(|it| it.place != Place::Here).or(arrivals.first()).map(|it| it.id.clone());
        if let Some((gone, next)) = making_way.zip(newcomer) {
            direct.put_away(&self.setup.folder(gone));
            self.close(gone);
            self.seats_at(gone).iter().for_each(|here| here.change_own().turn_to(&next));
            self.change_all(|own| {
                own.glance.take_if(|glance| glance.bot == gone);
                own.drafts.remove(gone);
            });
        }
        self.save();
        self.seats().iter().for_each(Here::tune);
        if self.now().is_up() {
            self.seats().iter().for_each(Here::open);
        }
        self.look_again();
    }

    /// What still comes from the bot's conversation so far isn't for its next one.
    fn close(&self, bot: &str) {
        let state = &mut *self.change();
        state.brains.remove(bot);
        if let Some(chat) = state.chats.get_mut(bot) {
            chat.close();
        }
        *state.restarts.entry(bot.into()).or_default() += 1;
        state.forget_progress(bot);
    }
}

/// The folders that the bots and their rounds use and that this computer doesn't have.
fn missing(arrivals: &[Arrival]) -> Vec<String> {
    let came = arrivals.iter().filter(|it| it.place != Place::Here).map(|it| &it.bot.profile);
    let folders =
        came.flat_map(|bot| bot.folders.iter().chain(bot.rounds.iter().filter_map(|round| round.access.folder.as_ref())));
    let mut missing: Vec<_> = folders.filter(|folder| !Path::new(folder).is_dir()).cloned().collect();
    missing.sort();
    missing.dedup();
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0123456789abcdef0123456789abcdef";

    fn setup() -> (tempfile::TempDir, Setup) {
        let folder = tempfile::tempdir().unwrap();
        let setup = Setup { support: folder.path().into(), ..Setup::real() };
        (folder, setup)
    }

    #[test]
    fn a_piece_can_come_twice_and_none_can_be_left_out() {
        let (_folder, setup) = setup();
        for (at, text) in [(0, "one"), (0, "one"), (3, "two"), (3, "two"), (6, "three")] {
            setup.write_part(ID, at, text).unwrap();
        }
        assert_eq!(fs::read_to_string(setup.moving(ID, "part").unwrap()).unwrap(), "onetwothree");
        assert!(setup.write_part(ID, 20, "later").is_err());
        assert!(setup.write_part("../settings", 0, "x").is_err());
        assert!(setup.write_part(ID, MOST, "x").is_err());

        // Half of a piece was written when the disk was full.
        fs::write(setup.moving(ID, "part").unwrap(), "onet").unwrap();
        setup.write_part(ID, 3, "two").unwrap();
        assert_eq!(fs::read_to_string(setup.moving(ID, "part").unwrap()).unwrap(), "onetwo");
    }

    #[test]
    fn only_a_whole_package_is_kept() {
        let (_folder, setup) = setup();
        let (file, part) = (setup.moving(ID, "json").unwrap(), setup.moving(ID, "part").unwrap());
        let all = r#"{"version":1,"at":0,"computer":"askEveryTime","speed":1.0,"groups":[],"skills":{"saved":{},"access":{}},"bots":[]}"#;
        let packed = Packed { size: all.len(), hash: hash(all.as_bytes()) };
        assert!(save(&file, &part, &packed).is_err(), "there's nothing");
        setup.write_part(ID, 0, &all[..20]).unwrap();
        assert!(save(&file, &part, &packed).is_err(), "it's half of it");
        assert!(!file.exists());
        setup.write_part(ID, 20, &all[20..]).unwrap();
        save(&file, &part, &packed).unwrap();
        save(&file, &part, &packed).unwrap();
        assert!(file.exists() && !part.exists());

        for other in [all.replace("\"version\":1", "\"version\":2"), "nonsense".into()] {
            setup.write_part(ID, 0, &other).unwrap();
            assert!(save(&file, &part, &Packed { size: other.len(), hash: hash(other.as_bytes()) }).is_err(), "{other}");
        }
    }

    #[test]
    fn a_name_that_is_taken_gets_a_number_that_fits() {
        let long = "A name of thirty letters or so";
        let mut roster = Roster::new(Profile::new("Waffle", "Harper"));
        roster.add("waffle 2", "", None, &[]);
        roster.add(long, "", None, &[]);
        assert_eq!(own_name(&roster, "Waffle", &[]), "Waffle 3");
        assert_eq!(own_name(&roster, long, &[]), "A name of thirty letters or 2");
        assert_eq!(own_name(&roster, "[Zebra]", &[]), "Zebra");
        let first = roster.bots()[0].id.clone();
        assert_eq!(own_name(&roster, "Waffle", &[&first]), "Waffle");
    }

    #[test]
    fn notes_from_since_the_bot_left_stay() {
        let note =
            |id: &str, text: &str, updated_at| Note { id: id.into(), topic: None, text: text.into(), labels: vec![], updated_at };
        let here =
            || vec![note("a", "old", 1), note("b", "new here", 9), note("c", "forgotten there", 1), note("d", "noted here", 9)];
        let there = [note("a", "changed there", 7), note("b", "old", 1)];
        let texts = |left_at| unite_notes(here(), &there, left_at).into_iter().map(|note| note.text).collect::<Vec<_>>();
        assert_eq!(texts(Some(5)), ["changed there", "new here", "noted here"]);
        assert_eq!(texts(None), ["changed there", "new here", "forgotten there", "noted here"]);
    }
}
