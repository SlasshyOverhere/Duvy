//! Person view: portrait, facts, biography and credit rails.
//!
//! `duvy_core` fills `PersonState` for TMDB person ids; the built-in sample
//! keeps the page alive while a lookup runs or when no core is available.

use std::time::Duration;

use duvy_core::Job;
use duvy_core::addons::MetaPreview;
use duvy_core::models::PersonDetails;
use rune::tok::motion;
use rune::{Cx, El, TextStyle, Tx, col, el, row, text};

use crate::components::art;
use crate::components::media::rail;
use crate::components::ui::{IconName, empty, icon};
use crate::route::Route;
use crate::state::App;
use crate::theme::{PAGE_MAX, RADIUS, RADIUS_SM, Theme};

const PAD: f32 = 48.0;

#[derive(Clone)]
pub struct Credit {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub year: String,
    pub poster: Option<String>,
}

#[derive(Clone)]
pub struct PersonProfile {
    pub id: String,
    pub name: String,
    pub department: String,
    pub born: String,
    pub age: u32,
    pub died: Option<String>,
    pub birthplace: String,
    pub credits: u32,
    pub since: String,
    pub biography: String,
    pub photo: Option<String>,
    pub popular: Vec<Credit>,
    pub latest: Vec<Credit>,
    pub upcoming: Vec<Credit>,
}

pub struct PersonState {
    pub people: Vec<PersonProfile>,
    /// The backend profile for the open person, once it lands.
    pub profile: Option<PersonProfile>,
    pub job: Option<Job<PersonDetails>>,
    /// Route id the current lookup belongs to.
    pub loaded_id: Option<String>,
}

impl PersonState {
    pub fn get(&self, id: &str) -> &PersonProfile {
        if let Some(profile) = &self.profile
            && profile.id == id
        {
            return profile;
        }
        self.people
            .iter()
            .find(|person| person.id == id)
            .unwrap_or(&self.people[0])
    }
}

/// Polls the open person's lookup; true only when visible state changed.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let Route::Person { id } = &s.route else {
        return false;
    };
    let Some(core) = s.core.clone() else {
        return false;
    };

    if s.person.loaded_id.as_deref() != Some(id.as_str()) {
        s.person.loaded_id = Some(id.clone());
        s.person.profile = None;
        s.person.job = id.parse::<i64>().ok().map(|id| core.person_details(id));
    }

    let Some(mut job) = s.person.job.take() else {
        return false;
    };
    match job.poll() {
        Some(Ok(person)) => {
            s.person.profile = Some(PersonProfile::from_details(&person));
            true
        }
        // Keep the sample profile when the lookup fails.
        Some(Err(_)) => false,
        None => {
            s.person.job = Some(job);
            tx.wake_after(Duration::from_millis(100));
            false
        }
    }
}

impl PersonProfile {
    fn from_details(person: &PersonDetails) -> Self {
        PersonProfile {
            id: person.id.to_string(),
            name: person.name.clone(),
            department: person.department.clone().unwrap_or_default(),
            born: person.birthday.clone().unwrap_or_default(),
            age: age_of(person.birthday.as_deref(), person.deathday.as_deref()),
            died: person.deathday.clone(),
            birthplace: person.place_of_birth.clone().unwrap_or_default(),
            credits: person.credits as u32,
            since: person.since.clone().unwrap_or_default(),
            biography: person.biography.clone().unwrap_or_default(),
            photo: person.photo.clone(),
            popular: credits(&person.popular),
            latest: credits(&person.latest),
            upcoming: credits(&person.upcoming),
        }
    }
}

fn credits(items: &[MetaPreview]) -> Vec<Credit> {
    items
        .iter()
        .map(|item| Credit {
            id: item.id.clone(),
            name: item.name.clone(),
            kind: item.media_type.clone(),
            year: item
                .release_info
                .as_deref()
                .filter(|info| info.chars().count() >= 4)
                .map(|info| info.chars().take(4).collect())
                .unwrap_or_default(),
            poster: item.poster.clone(),
        })
        .collect()
}

fn age_of(birthday: Option<&str>, deathday: Option<&str>) -> u32 {
    let Some(birth) = birthday.and_then(year_of) else {
        return 0;
    };
    let end = deathday.and_then(year_of).unwrap_or_else(current_year);
    end.saturating_sub(birth).max(0) as u32
}

fn year_of(date: &str) -> Option<i32> {
    date.get(..4)?.parse().ok()
}

fn current_year() -> i32 {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    (1970 + seconds / 31_556_952) as i32
}

impl Default for PersonState {
    fn default() -> Self {
        PersonState {
            people: vec![
                profile(
                    "mara-voss",
                    "Mara Voss",
                    "Actor",
                    "14 March 1982",
                    44,
                    None,
                    "Seattle, Washington, USA",
                    38,
                    "2004",
                    "Mara Voss is an American actor known for quietly forensic leading roles. She trained at the Cornish College of the Arts and spent a decade in regional theatre before television. Glass Harbor is her third series with the same creative team.",
                ),
                profile(
                    "elias-chen",
                    "Elias Chen",
                    "Actor",
                    "2 June 1975",
                    51,
                    None,
                    "Sacramento, California, USA",
                    54,
                    "1998",
                    "Elias Chen is an actor and occasional director who moves between prestige drama and character comedy. He is a founding member of the Delta Street Theater, and has narrated two long-running documentary series.",
                ),
                profile(
                    "nadia-okonkwo",
                    "Nadia Okonkwo",
                    "Actor",
                    "8 September 1990",
                    36,
                    None,
                    "Lagos, Nigeria",
                    27,
                    "2011",
                    "Nadia Okonkwo is a Nigerian-British actor and writer. She studied medicine before switching to drama, a detour she credits for the precision she brings to clinical roles. She lives in London with her family.",
                ),
                profile(
                    "tomas-reyes",
                    "Tomas Reyes",
                    "Director",
                    "21 January 1968",
                    58,
                    None,
                    "San Antonio, Texas, USA",
                    46,
                    "1992",
                    "Tomas Reyes is a director and cinematographer who built his reputation on handheld coastal thrillers. He shot the first season of Glass Harbor himself during a nine-week winter shoot on the Oregon coast.",
                ),
                profile(
                    "june-park",
                    "June Park",
                    "Actor",
                    "30 November 1996",
                    30,
                    None,
                    "Seoul, South Korea",
                    19,
                    "2015",
                    "June Park is a South Korean-American actor and musician. She joined Glass Harbor after a breakout run in the ensemble drama Nine Blocks, and composes the piano pieces her character plays on screen.",
                ),
                profile(
                    "arthur-bell",
                    "Arthur Bell",
                    "Actor",
                    "12 April 1938",
                    81,
                    Some("2 November 2019"),
                    "Bristol, England",
                    92,
                    "1961",
                    "Arthur Bell was a British character actor with ninety-two screen credits across six decades, best remembered for his weary sea captains and small-town judges. Glass Harbor's second season is dedicated to him.",
                ),
            ],
            profile: None,
            job: None,
            loaded_id: None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn profile(
    id: &'static str,
    name: &'static str,
    department: &'static str,
    born: &'static str,
    age: u32,
    died: Option<&'static str>,
    birthplace: &'static str,
    credits: u32,
    since: &'static str,
    biography: &'static str,
) -> PersonProfile {
    PersonProfile {
        id: id.into(),
        name: name.into(),
        department: department.into(),
        born: born.into(),
        age,
        died: died.map(Into::into),
        birthplace: birthplace.into(),
        credits,
        since: since.into(),
        biography: biography.into(),
        photo: None,
        popular: vec![
            credit("glass-harbor", "Glass Harbor", "series", "2024"),
            credit("the-long-pier", "The Long Pier", "movie", "2022"),
            credit("salt-in-the-wire", "Salt in the Wire", "movie", "2021"),
            credit("low-tide", "Low Tide", "series", "2019"),
            credit("breakwater", "Breakwater", "movie", "2018"),
        ],
        latest: vec![
            credit("high-water", "High Water", "series", "2025"),
            credit("driftwood", "Driftwood", "movie", "2025"),
            credit("dead-reckoning", "Dead Reckoning", "series", "2024"),
        ],
        upcoming: vec![
            credit("the-dry-dock", "The Dry Dock", "movie", "2026"),
            credit("ballast", "Ballast", "series", "2026"),
        ],
    }
}

fn credit(id: &str, name: &str, kind: &str, year: &str) -> Credit {
    Credit {
        id: id.into(),
        name: name.into(),
        kind: kind.into(),
        year: year.into(),
        poster: None,
    }
}

pub fn view(s: &App, _cx: &mut Cx<App>, id: &str) -> El {
    let t = s.theme;
    let person = s.person.get(id);
    band(
        page_column().gap(24.0).child(back_button(t)).child(
            row()
                .w_full()
                .gap(48.0)
                .items_start()
                .child(sidebar(t, person))
                .child(content(t, person)),
        ),
    )
}

fn band(inner: El) -> El {
    row().w_full().justify_center().child(inner)
}

fn page_column() -> El {
    col().w_full().max_w(PAGE_MAX).padding(PAD)
}

fn back_button(t: Theme) -> El {
    row()
        .key("person-back")
        .w_fit()
        .padding(6.0)
        .px(10.0)
        .radius(RADIUS_SM)
        .gap(6.0)
        .items_center()
        .hover_fill(t.text.alpha(0.06))
        .motion(motion::SNAPPY)
        .role("button")
        .label("Back")
        .on_press(|s: &mut App| s.go_back())
        .child(icon(IconName::Back, 16.0).color(t.muted))
        .child(
            text("Back")
                .font(TextStyle::new(13.0, 500.0))
                .color(t.muted),
        )
}

fn sidebar(t: Theme, person: &PersonProfile) -> El {
    let born = match (&person.died, person.age) {
        (Some(died), age) if !person.born.is_empty() => {
            format!("{} · died {} · {} years", person.born, died, age)
        }
        (None, age) if !person.born.is_empty() && age > 0 => {
            format!("{} · {} years", person.born, age)
        }
        _ => person.born.clone(),
    };
    let credits = if person.since.is_empty() {
        format!("{} titles", person.credits)
    } else {
        format!("{} titles · since {}", person.credits, person.since)
    };
    col()
        .w(300.0)
        .min_w(0.0)
        .gap(18.0)
        .child(
            el().w(190.0)
                .h(190.0)
                .radius(95.0)
                .clip_rounded(95.0)
                .fill(t.surface_2)
                .outline(1.0, -1.0, t.line)
                .center()
                .child(
                    text(letter(&person.name))
                        .font(TextStyle::new(48.0, 600.0))
                        .color(t.faint),
                )
                .child(art::img(t, person.photo.as_deref(), 190.0, 190.0, 95.0).absolute(0.0, 0.0)),
        )
        .child(
            text(person.name.as_str())
                .font(TextStyle::new(38.0, 700.0).tracking(-1.0))
                .color(t.text)
                .max_lines(2),
        )
        .child(
            text(person.department.as_str())
                .font(TextStyle::new(13.0, 400.0))
                .color(t.faint),
        )
        .child(
            col()
                .gap(15.0)
                .child(fact(
                    t,
                    "Born",
                    if born.is_empty() {
                        "Unknown"
                    } else {
                        born.as_str()
                    },
                ))
                .child(fact(
                    t,
                    "Place of birth",
                    if person.birthplace.is_empty() {
                        "Unknown"
                    } else {
                        person.birthplace.as_str()
                    },
                ))
                .child(fact(t, "Credits", &credits)),
        )
        .child(
            col()
                .gap(9.0)
                .child(
                    text("Biography")
                        .font(TextStyle::new(11.5, 600.0))
                        .color(t.faint),
                )
                .child(
                    text(if person.biography.is_empty() {
                        "No biography yet."
                    } else {
                        person.biography.as_str()
                    })
                    .font(TextStyle::new(13.5, 400.0).lh(22.0))
                    .color(t.muted)
                    .wrap(),
                ),
        )
}

fn fact(t: Theme, label: &str, value: &str) -> El {
    col()
        .gap(3.0)
        .child(text(label).font(TextStyle::new(11.5, 600.0)).color(t.faint))
        .child(
            text(value)
                .font(TextStyle::new(13.0, 400.0).lh(19.5))
                .color(t.muted)
                .wrap(),
        )
}

fn content(t: Theme, person: &PersonProfile) -> El {
    let rails = [
        ("Popular", &person.popular),
        ("Latest", &person.latest),
        ("Upcoming", &person.upcoming),
    ];
    let shown: Vec<_> = rails
        .into_iter()
        .filter(|(_, items)| !items.is_empty())
        .collect();
    let mut column = col().grow(1.0).min_w(0.0);
    for (title, items) in &shown {
        column = column.child(rail(
            t,
            title,
            None,
            items.iter().map(|credit| credit_card(t, credit)),
        ));
    }
    if shown.is_empty() {
        column = column.child(empty(
            t,
            "No credits yet",
            "No titles are attached to this person yet.",
        ));
    }
    column
}

fn credit_card(t: Theme, credit: &Credit) -> El {
    let id = credit.id.clone();
    let kind = credit.kind.clone();
    let sub = format!(
        "{} · {}",
        credit.year,
        if credit.kind == "series" {
            "Show"
        } else {
            "Movie"
        }
    );
    poster_art_card(
        t,
        &credit.name,
        &sub,
        credit.poster.as_deref(),
        move |s: &mut App| {
            s.navigate(Route::Details {
                id: id.clone(),
                kind: kind.clone(),
                preview: None,
            });
        },
    )
}

/// A 2:3 poster with real artwork and a caption, matching `.poster-card`.
fn poster_art_card(
    t: Theme,
    name: &str,
    sub: &str,
    poster: Option<&str>,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    let (w, h) = (200.0, 300.0);
    col()
        .w(w)
        .gap(9.0)
        .child(
            el().key(name.to_string())
                .w(w)
                .h(h)
                .radius(RADIUS)
                .clip_rounded(RADIUS)
                .fill(t.text.alpha(0.05))
                .hover_fill(t.text.alpha(0.09))
                .motion(motion::SNAPPY)
                .role("button")
                .label(name)
                .on_press(move |s: &mut App| on_press(s))
                .center()
                .child(
                    text(initial(name))
                        .font(TextStyle::new(34.0, 600.0))
                        .color(t.muted),
                )
                .child(art::img(t, poster, w, h, RADIUS).absolute(0.0, 0.0)),
        )
        .child(
            text(name.to_string())
                .font(TextStyle::new(15.0, 600.0))
                .color(t.text)
                .max_lines(1)
                .truncate(),
        )
        .child(
            text(sub.to_string())
                .font(TextStyle::new(13.0, 400.0))
                .color(t.faint)
                .max_lines(1)
                .truncate(),
        )
}

fn initial(name: &str) -> String {
    name.chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string()
}

fn letter(name: &str) -> String {
    name.chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::Route;
    use rune::{Env, Runtime};

    fn frame(s: &App, cx: &mut Cx<App>) -> El {
        view(s, cx, "mara-voss")
    }

    fn press(rt: &mut Runtime<App>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
    }

    #[test]
    fn back_and_credit_navigation_work() {
        let mut rt = Runtime::new(
            App::placeholder(),
            frame,
            (1440.0, 1600.0),
            Env::new(true, 1.0),
        );
        rt.update(|s, _| {
            s.navigate(Route::Person {
                id: "mara-voss".into(),
            })
        });
        rt.frame(0.0);
        press(&mut rt, "person-back");
        assert_eq!(rt.state.route, Route::Home);
        press(&mut rt, "Glass Harbor");
        assert!(matches!(rt.state.route, Route::Details { .. }));
    }
}
