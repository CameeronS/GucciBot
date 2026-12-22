use jiff::Timestamp;
use serde::{Deserialize, Deserializer};

use crate::{
    mail::{
        is_from,
        letter::{Heading, Letter, one_line, person, plain, readable},
    },
    view::Watched,
};

/// A letter as Graph has it. It writes null for what isn't there.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    id: String,
    #[serde(default, deserialize_with = "or_nothing")]
    conversation_id: String,
    received_date_time: Option<Timestamp>,
    #[serde(default, deserialize_with = "or_nothing")]
    subject: String,
    from: Option<Person>,
    #[serde(default)]
    to_recipients: Vec<Person>,
    #[serde(default)]
    reply_to: Vec<Person>,
    #[serde(default, deserialize_with = "or_nothing")]
    internet_message_id: String,
    #[serde(default, deserialize_with = "or_nothing")]
    internet_message_headers: Vec<Header>,
    #[serde(default, deserialize_with = "or_nothing")]
    body: Body,
    importance: Option<String>,
    inference_classification: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Person {
    #[serde(deserialize_with = "or_nothing")]
    email_address: Address,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Address {
    #[serde(deserialize_with = "or_nothing")]
    name: String,
    #[serde(deserialize_with = "or_nothing")]
    address: String,
}

#[derive(Deserialize)]
struct Header {
    name: String,
    #[serde(default, deserialize_with = "or_nothing")]
    value: String,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Body {
    #[serde(deserialize_with = "or_nothing")]
    content_type: String,
    #[serde(deserialize_with = "or_nothing")]
    content: String,
}

/// Treats null as if it weren't there.
pub fn or_nothing<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(from: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(from)?.unwrap_or_default())
}

impl Person {
    pub fn is(&self, email: &str) -> bool {
        self.email_address.address.eq_ignore_ascii_case(email)
    }

    pub fn written(&self) -> String {
        person(&self.email_address.name, &self.email_address.address)
    }
}

fn people(people: &[Person]) -> String {
    people.iter().map(Person::written).collect::<Vec<_>>().join(", ")
}

impl Body {
    /// Microsoft was asked for plain text. Should it give a web page all the same, only its words stay.
    pub fn text(&self) -> String {
        if self.content_type.eq_ignore_ascii_case("text") { plain(&self.content) } else { readable(&self.content) }
    }
}

impl Message {
    pub fn at(&self) -> i64 {
        self.received_date_time.map_or(0, Timestamp::as_millisecond)
    }

    pub fn is_from(&self, email: &str) -> bool {
        self.from.as_ref().is_some_and(|it| it.is(email))
    }

    pub fn is_about(&self, what: &Watched) -> bool {
        let is = |it: &Option<String>, what: &str| it.as_ref().is_some_and(|it| it.eq_ignore_ascii_case(what));
        match what {
            Watched::From(sender) => is_from(sender, &self.heading()),
            Watched::Important => is(&self.importance, "high"),
            Watched::Primary => is(&self.inference_classification, "focused"),
            // Gmail's.
            Watched::Updates | Watched::Promotions | Watched::Social | Watched::Forums => false,
        }
    }

    pub fn heading(&self) -> Heading {
        Heading {
            id: self.id.clone(),
            from: self.from.as_ref().map(Person::written).unwrap_or_default(),
            subject: one_line(&self.subject),
            at: self.at(),
        }
    }

    pub fn letter(self) -> Letter {
        let heading = self.heading();
        let reply_to = people(&self.reply_to);
        let references = self.internet_message_headers.iter().find(|it| it.name.eq_ignore_ascii_case("References"));
        Letter {
            to: people(&self.to_recipients),
            reply_to: if reply_to.is_empty() { heading.from.clone() } else { reply_to },
            message_id: one_line(&self.internet_message_id),
            references: references.map(|it| one_line(&it.value)).unwrap_or_default(),
            text: self.body.text(),
            thread: self.conversation_id,
            heading,
        }
    }
}
