//! A question for the user with a few options to pick from, and room for their own words. Only the user answers it.

use serde::{Deserialize, Serialize};

/// The most options a question has, so each has a number key.
pub const MOST_OPTIONS: usize = 9;

const NUMBERS: [&str; MOST_OPTIONS] = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
const ORDINALS: [&str; MOST_OPTIONS] = ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub text: String,
    pub options: Vec<String>,
    /// Whether the user may pick more than one.
    pub several: bool,
}

/// What the user chose: options by their place in the question, and their own words.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Picked {
    pub options: Vec<usize>,
    pub other: Option<String>,
}

impl Question {
    /// `several: QUESTION | OPTION | OPTION`, or `one:` or nothing before it for a single pick. Options that are empty or
    /// there already are left out. Without a question, or with too few or too many options, it's no question.
    pub fn parse(body: &str) -> Option<Self> {
        let (several, body) = match body.split_once(':') {
            Some((mode, rest)) if mode.trim().eq_ignore_ascii_case("several") => (true, rest),
            Some((mode, rest)) if mode.trim().eq_ignore_ascii_case("one") => (false, rest),
            _ => (false, body),
        };
        let mut parts = body.split('|').map(str::trim);
        let text = parts.next()?.to_string();
        let mut options: Vec<String> = vec![];
        for option in parts {
            if !option.is_empty() && !options.iter().any(|it| it.to_lowercase() == option.to_lowercase()) {
                options.push(option.into());
            }
        }
        (!text.is_empty() && (2..=MOST_OPTIONS).contains(&options.len())).then_some(Self { text, options, several })
    }

    /// What the card sent, as long as it fits the question.
    pub fn check(&self, picked: Picked) -> Result<Picked, &'static str> {
        let picked = Picked::new(picked.options, picked.other);
        if picked.options.iter().any(|&option| option >= self.options.len()) {
            return Err("That option isn't there.");
        }
        match (self.several, picked.options.len(), &picked.other) {
            (_, 0, None) => Err("Pick an option or write an answer."),
            (false, 1.., Some(_)) => Err("Pick one option or write an answer, not both."),
            (false, 2.., None) => Err("Pick only one option."),
            _ => Ok(picked),
        }
    }

    /// A typed or spoken reply. Only words that clearly name options count as picks, such as "2", "the second one" or
    /// an option itself. Anything else is the user's own words.
    pub fn understand(&self, words: &str) -> Picked {
        let own = || Picked::new(vec![], Some(words.into()));
        if let Some(option) = self.option(words) {
            return Picked::new(vec![option], None);
        }
        if !self.several {
            return own();
        }
        let lower = words.to_lowercase();
        let parts: Vec<_> = lower.split([',', '&']).flat_map(|part| part.split(" and ")).map(str::trim).collect();
        let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty() && *part != "and").collect();
        match parts.iter().map(|part| self.option(part)).collect::<Option<Vec<_>>>() {
            Some(options) if !options.is_empty() => Picked::new(options, None),
            _ => own(),
        }
    }

    /// The question as it's read aloud.
    pub fn spoken(&self) -> String {
        let text = self.text.trim_end();
        let end = if text.ends_with(['?', '.', '!']) { "" } else { "?" };
        let options: Vec<_> = self
            .options
            .iter()
            .enumerate()
            .map(|(at, option)| format!("{}, {}.", at + 1, option.trim_end_matches('.')))
            .collect();
        let pick = if self.several { " Pick any of:" } else { "" };
        format!("{text}{end}{pick} {} Or say something else.", options.join(" "))
    }

    /// What the user chose, in a few words, such as "Postgres and SQLite".
    pub fn answer(&self, picked: &Picked) -> String {
        let names: Vec<&str> = picked.options.iter().filter_map(|&at| self.options.get(at)).map(String::as_str).collect();
        match (&picked.other, names.is_empty()) {
            (Some(other), true) => format!("“{other}”"),
            (Some(other), false) => format!("{}, and “{other}”", listed(&names)),
            (None, _) => listed(&names),
        }
    }

    /// The option these words name, if they name one and only one.
    fn option(&self, words: &str) -> Option<usize> {
        let label = words.trim().to_lowercase();
        if let Some(at) = self.options.iter().position(|option| option.to_lowercase() == label) {
            return Some(at);
        }
        let words = plain(words);
        if words.is_empty() {
            return None;
        }
        let mut matches = self.options.iter().enumerate().filter(|(_, option)| plain(option) == words);
        if let Some((at, _)) = matches.next() {
            return matches.next().is_none().then_some(at);
        }
        let number = match words.parse::<usize>() {
            Ok(number) => number.checked_sub(1)?,
            Err(_) => NUMBERS.iter().chain(&ORDINALS).position(|it| *it == words)? % MOST_OPTIONS,
        };
        (number < self.options.len()).then_some(number)
    }
}

impl Picked {
    /// The options in order, each once, and words only when there are some.
    pub fn new(mut options: Vec<usize>, other: Option<String>) -> Self {
        options.sort_unstable();
        options.dedup();
        Self { options, other: other.map(|it| it.trim().to_string()).filter(|it| !it.is_empty()) }
    }
}

/// Lowercase, without the punctuation around it or words such as "option" in front.
fn plain(words: &str) -> String {
    let mut text = words.trim().trim_end_matches(['.', '!', '?', ',']).to_lowercase();
    while let Some(rest) = ["the ", "option ", "number "].iter().find_map(|word| text.strip_prefix(word)) {
        text = rest.trim_start().to_string();
    }
    for word in [" one", " option"] {
        if let Some(rest) = text.strip_suffix(word) {
            text = rest.trim_end().to_string();
        }
    }
    text
}

fn listed(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).into(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database() -> Question {
        Question::parse("Which database? | Postgres | SQLite | Keep JSON files").unwrap()
    }

    fn toppings() -> Question {
        Question::parse("several: Which toppings? | Cheese | Ham | Salt and pepper").unwrap()
    }

    fn picked(options: &[usize], other: Option<&str>) -> Picked {
        Picked { options: options.to_vec(), other: other.map(String::from) }
    }

    #[test]
    fn a_question_has_its_options_and_how_many_may_be_picked() {
        let asked = database();
        assert_eq!((asked.text.as_str(), asked.several), ("Which database?", false));
        assert_eq!(asked.options, ["Postgres", "SQLite", "Keep JSON files"]);
        assert!(toppings().several);
        assert!(!Question::parse("One: Which? | A | B").unwrap().several);
        assert!(Question::parse(" SEVERAL :Which? | A | B").unwrap().several);
        let colon = Question::parse("Time: morning or evening? | Morning | Evening").unwrap();
        assert_eq!(colon.text, "Time: morning or evening?");
    }

    #[test]
    fn empty_and_repeated_options_are_left_out() {
        let asked = Question::parse("Which? | A ||  | a | B | A ").unwrap();
        assert_eq!(asked.options, ["A", "B"]);
    }

    #[test]
    fn too_few_or_too_many_options_or_no_question_is_none() {
        assert_eq!(Question::parse("Which? | A"), None);
        assert_eq!(Question::parse("Which? | A | a"), None);
        assert_eq!(Question::parse("Which?"), None);
        assert_eq!(Question::parse(" | A | B"), None);
        assert_eq!(Question::parse("several: | A | B"), None);
        let ten = (1..=10).map(|n| format!("| {n}")).collect::<String>();
        assert_eq!(Question::parse(&format!("Which? {ten}")), None);
    }

    #[test]
    fn numbers_words_and_options_themselves_pick() {
        let asked = database();
        for words in ["2", "two", "Second", "the second one", "Option 2.", "number two", "sqlite", "SQLite!", " 2 "] {
            assert_eq!(asked.understand(words), picked(&[1], None), "{words}");
        }
        assert_eq!(asked.understand("keep json files"), picked(&[2], None));
    }

    #[test]
    fn punctuation_can_distinguish_options() {
        let asked = Question::parse("several: Languages? | C++ | C# | C").unwrap();
        assert_eq!(asked.understand("C# and C."), picked(&[1, 2], None));
    }

    #[test]
    fn anything_else_is_the_users_own_words() {
        let asked = database();
        for words in ["4", "zero", "Postgres or SQLite", "1 and 2", "use mongo"] {
            assert_eq!(asked.understand(words), picked(&[], Some(words)), "{words}");
        }
    }

    #[test]
    fn several_can_be_listed() {
        let asked = toppings();
        assert_eq!(asked.understand("1 and 2"), picked(&[0, 1], None));
        assert_eq!(asked.understand("ham, cheese"), picked(&[0, 1], None));
        assert_eq!(asked.understand("third, first and two"), picked(&[0, 1, 2], None));
        assert_eq!(asked.understand("Salt and pepper"), picked(&[2], None));
        assert_eq!(asked.understand("ham and olives"), picked(&[], Some("ham and olives")));
    }

    #[test]
    fn the_card_may_only_send_what_fits() {
        let (one, several) = (database(), toppings());
        assert_eq!(one.check(picked(&[1], None)), Ok(picked(&[1], None)));
        assert_eq!(one.check(picked(&[], Some("  mine "))), Ok(picked(&[], Some("mine"))));
        assert!(one.check(picked(&[0, 1], None)).is_err());
        assert!(one.check(picked(&[0], Some("mine"))).is_err());
        assert!(one.check(picked(&[], Some("  "))).is_err());
        assert!(one.check(picked(&[3], None)).is_err());
        assert_eq!(several.check(picked(&[2, 0, 2], Some("olives"))), Ok(picked(&[0, 2], Some("olives"))));
        assert!(several.check(picked(&[], None)).is_err());
    }

    #[test]
    fn the_answer_and_question_in_words() {
        let asked = toppings();
        assert_eq!(asked.answer(&picked(&[0], None)), "Cheese");
        assert_eq!(asked.answer(&picked(&[0, 1], None)), "Cheese and Ham");
        assert_eq!(asked.answer(&picked(&[0, 1, 2], None)), "Cheese, Ham and Salt and pepper");
        assert_eq!(asked.answer(&picked(&[], Some("olives"))), "“olives”");
        assert_eq!(asked.answer(&picked(&[1], Some("olives"))), "Ham, and “olives”");
        assert_eq!(database().spoken(), "Which database? 1, Postgres. 2, SQLite. 3, Keep JSON files. Or say something else.");
        let spoken = Question::parse("several: Which toppings | Cheese | Ham.").unwrap().spoken();
        assert_eq!(spoken, "Which toppings? Pick any of: 1, Cheese. 2, Ham. Or say something else.");
    }
}
