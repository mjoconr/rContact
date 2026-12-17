//! On-demand address lookup through OpenStreetMap Nominatim.
//!
//! Nothing is sent while the user types: the frontend calls [lookup_address] only when
//! the user clicks Look up / Search, and only the search text goes out. Requests follow
//! the Nominatim usage policy: an identifying User-Agent and at most one request a second.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

const ENDPOINT: &str = "https://nominatim.openstreetmap.org/search";
const MAX_RESULTS: &str = "5";
const TIMEOUT: Duration = Duration::from_secs(10);
const MIN_INTERVAL: Duration = Duration::from_secs(1);
const MAX_QUERY_CHARS: usize = 300;

/// One suggestion, already split into rContact's address fields.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AddressSuggestion {
    pub display_name: String,
    pub street: String,
    pub city: String,
    pub state: String,
    pub zip: String,
    pub country: String,
}

impl AddressSuggestion {
    fn fields(&self) -> (&str, &str, &str, &str, &str) {
        (
            &self.street,
            &self.city,
            &self.state,
            &self.zip,
            &self.country,
        )
    }
}

#[derive(Debug, Deserialize)]
struct Place {
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    address: serde_json::Map<String, serde_json::Value>,
}

/// Time of the last request sent, so requests stay at least a second apart.
static LAST_REQUEST: Mutex<Option<Instant>> = Mutex::new(None);

/// How long to wait before the next request may go out, and book that slot.
fn reserve_slot(now: Instant) -> Duration {
    let mut last = LAST_REQUEST.lock().unwrap_or_else(|e| e.into_inner());
    let start = match *last {
        Some(prev) if prev + MIN_INTERVAL > now => prev + MIN_INTERVAL,
        _ => now,
    };
    *last = Some(start);
    start.saturating_duration_since(now)
}

/// Trim and check the search text. Returns a friendly message when it can't be used.
pub fn clean_query(query: &str) -> Result<String, String> {
    let q = query.split_whitespace().collect::<Vec<_>>().join(" ");
    if q.is_empty() {
        return Err("Type part of an address to look up.".into());
    }
    if q.chars().count() > MAX_QUERY_CHARS {
        return Err("That search is too long. Try just the street, suburb and country.".into());
    }
    Ok(q)
}

#[tauri::command]
pub async fn lookup_address(
    query: String,
    language: Option<String>,
) -> Result<Vec<AddressSuggestion>, String> {
    let q = clean_query(&query)?;
    let wait = reserve_slot(Instant::now());
    if !wait.is_zero() {
        tokio::time::sleep(wait).await;
    }
    let client = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .user_agent(concat!(
            "rContact/",
            env!("CARGO_PKG_VERSION"),
            " (https://github.com/mjoconr/rContact)"
        ))
        .build()
        .map_err(|_| "Address lookup isn't available right now.".to_string())?;
    let lang = language
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty() && l.len() <= 35 && l.is_ascii())
        .unwrap_or_else(|| "en".into());
    let resp = client
        .get(ENDPOINT)
        .query(&[
            ("format", "jsonv2"),
            ("addressdetails", "1"),
            ("limit", MAX_RESULTS),
            ("q", q.as_str()),
        ])
        .header(reqwest::header::ACCEPT_LANGUAGE, lang)
        .send()
        .await
        .map_err(|e| request_error(&e))?;
    let status = resp.status();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS || status == reqwest::StatusCode::FORBIDDEN
    {
        return Err("The address service is busy. Wait a minute and try again.".into());
    }
    if !status.is_success() {
        return Err(format!(
            "The address service couldn't answer (error {}). Try again later.",
            status.as_u16()
        ));
    }
    let body = resp.text().await.map_err(|e| request_error(&e))?;
    parse_results(&body)
}

fn request_error(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "The address service took too long to answer. Try again.".into()
    } else if e.is_connect() || e.is_request() {
        "Couldn't reach the address service. Check that you're online.".into()
    } else {
        "The address lookup failed. Try again.".into()
    }
}

/// Parse a Nominatim jsonv2 search response into suggestions.
pub fn parse_results(body: &str) -> Result<Vec<AddressSuggestion>, String> {
    let places: Vec<Place> = serde_json::from_str(body)
        .map_err(|_| "The address service sent an answer rContact couldn't read.".to_string())?;
    let mut out: Vec<AddressSuggestion> = Vec::new();
    for p in places {
        let s = to_suggestion(&p);
        // Several places at one address (shops in a building) would fill the same fields: keep the first.
        if !out.iter().any(|o| o.fields() == s.fields()) {
            out.push(s);
        }
    }
    Ok(out)
}

/// Countries where the house number goes after the street name ("Hauptstraße 5").
const NUMBER_AFTER_STREET: &[&str] = &[
    "de", "at", "ch", "nl", "be", "it", "es", "pt", "pl", "cz", "sk", "si", "hr", "rs", "ba", "dk",
    "se", "no", "fi", "is", "ee", "lv", "lt", "hu", "ro", "bg", "gr", "tr", "ru", "ua", "by", "li",
    "lu", "ar", "cl", "mx", "br", "uy", "pe", "co", "ve",
];

/// Countries where "City / Suburb" means the suburb or town, not the metropolitan city.
const SUBURB_FIRST: &[&str] = &["au", "nz"];

/// Countries whose postal addresses use the short state code (SA, NSW, CA, ON…).
const SHORT_STATE: &[&str] = &["au", "us", "ca"];

fn to_suggestion(p: &Place) -> AddressSuggestion {
    let a = &p.address;
    let get = |k: &str| -> String {
        a.get(k)
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let first = |keys: &[&str]| -> String {
        keys.iter()
            .map(|k| get(k))
            .find(|v| !v.is_empty())
            .unwrap_or_default()
    };
    let cc = get("country_code").to_ascii_lowercase();

    let road = first(&[
        "road",
        "pedestrian",
        "footway",
        "path",
        "cycleway",
        "square",
        "place",
    ]);
    let number = get("house_number");
    let street = if road.is_empty() {
        // No street: a named building or farm/hamlet is the best first line.
        let named = first(&["building", "hamlet", "isolated_dwelling", "farm"]);
        join_space(&number, &named)
    } else if NUMBER_AFTER_STREET.contains(&cc.as_str()) {
        join_space(&road, &number)
    } else {
        join_space(&number, &road)
    };

    let city = if SUBURB_FIRST.contains(&cc.as_str()) {
        first(&[
            "suburb",
            "town",
            "village",
            "hamlet",
            "locality",
            "city_district",
            "city",
            "municipality",
        ])
    } else {
        first(&[
            "city",
            "town",
            "village",
            "municipality",
            "hamlet",
            "locality",
            "suburb",
            "city_district",
        ])
    };
    // Don't repeat a hamlet used as the street line as the town too.
    let city = if !city.is_empty() && street.ends_with(&city) && road.is_empty() {
        first(&["town", "village", "municipality", "city", "county"])
    } else {
        city
    };

    let iso = get("ISO3166-2-lvl4");
    let short = iso
        .split_once('-')
        .map(|(_, code)| code.to_string())
        .filter(|c| !c.is_empty() && c.chars().all(|ch| ch.is_ascii_alphanumeric()));
    let state = match short {
        Some(code) if SHORT_STATE.contains(&cc.as_str()) => code,
        _ => first(&["state", "region", "province", "state_district", "county"]),
    };

    AddressSuggestion {
        display_name: p.display_name.trim().to_string(),
        street,
        city,
        state,
        zip: get("postcode"),
        country: get("country"),
    }
}

fn join_space(a: &str, b: &str) -> String {
    format!("{a} {b}").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(json: &str) -> AddressSuggestion {
        let body = format!("[{{\"display_name\":\"x\",\"address\":{json}}}]");
        parse_results(&body).unwrap().remove(0)
    }

    #[test]
    fn australian_cbd_address() {
        let s = one(
            r#"{"building":"1KW","house_number":"1","road":"King William Street","city_district":"Adelaide","city":"Adelaide","state":"South Australia","ISO3166-2-lvl4":"AU-SA","postcode":"5000","country":"Australia","country_code":"au"}"#,
        );
        assert_eq!(s.street, "1 King William Street");
        assert_eq!(s.city, "Adelaide");
        assert_eq!(s.state, "SA");
        assert_eq!(s.zip, "5000");
        assert_eq!(s.country, "Australia");
    }

    #[test]
    fn australian_suburb_wins_over_city() {
        let s = one(
            r#"{"house_number":"1","road":"King William Street","suburb":"Rosewater","city":"Adelaide","state":"South Australia","ISO3166-2-lvl4":"AU-SA","postcode":"5013","country":"Australia","country_code":"au"}"#,
        );
        assert_eq!(s.city, "Rosewater");
        assert_eq!(s.state, "SA");
    }

    #[test]
    fn australian_country_town_without_street() {
        let s = one(
            r#"{"town":"Burra","state":"South Australia","ISO3166-2-lvl4":"AU-SA","country":"Australia","country_code":"au"}"#,
        );
        assert_eq!(s.street, "");
        assert_eq!(s.city, "Burra");
        assert_eq!(s.state, "SA");
        assert_eq!(s.zip, "");
    }

    #[test]
    fn new_south_wales_code() {
        let s = one(
            r#"{"house_number":"2","road":"Macquarie Street","suburb":"Sydney","city":"Sydney","state":"New South Wales","ISO3166-2-lvl4":"AU-NSW","postcode":"2000","country":"Australia","country_code":"au"}"#,
        );
        assert_eq!(s.state, "NSW");
    }

    #[test]
    fn us_address_uses_city_and_state_code() {
        let s = one(
            r#"{"house_number":"1600","road":"Pennsylvania Avenue","hamlet":"Rockland","town":"Belpre","county":"Washington County","state":"Ohio","ISO3166-2-lvl4":"US-OH","postcode":"45714","country":"United States","country_code":"us"}"#,
        );
        assert_eq!(s.street, "1600 Pennsylvania Avenue");
        assert_eq!(s.city, "Belpre");
        assert_eq!(s.state, "OH");
        assert_eq!(s.zip, "45714");
    }

    #[test]
    fn uk_address_keeps_city_and_full_state() {
        let s = one(
            r#"{"office":"10 Downing Street","house_number":"10","road":"Downing Street","quarter":"Westminster","suburb":"Covent Garden","city":"City of Westminster","state":"England","ISO3166-2-lvl4":"GB-ENG","postcode":"SW1A 2AA","country":"United Kingdom","country_code":"gb"}"#,
        );
        assert_eq!(s.street, "10 Downing Street");
        assert_eq!(s.city, "City of Westminster");
        assert_eq!(s.state, "England");
        assert_eq!(s.zip, "SW1A 2AA");
    }

    #[test]
    fn german_address_puts_number_after_street() {
        let s = one(
            r#"{"house_number":"1","road":"Unter den Linden","suburb":"Mitte","borough":"Mitte","city":"Berlin","ISO3166-2-lvl4":"DE-BE","postcode":"10117","country":"Germany","country_code":"de"}"#,
        );
        assert_eq!(s.street, "Unter den Linden 1");
        assert_eq!(s.city, "Berlin");
        assert_eq!(s.state, "");
        assert_eq!(s.country, "Germany");
    }

    #[test]
    fn french_region_fallback() {
        let s = one(
            r#"{"house_number":"5","road":"Avenue Anatole France","city":"Paris","state":"Île-de-France","ISO3166-2-lvl4":"FR-IDF","postcode":"75007","country":"France","country_code":"fr"}"#,
        );
        assert_eq!(s.street, "5 Avenue Anatole France");
        assert_eq!(s.state, "Île-de-France");
    }

    #[test]
    fn rural_hamlet_without_road() {
        let s = one(
            r#"{"hamlet":"Hill River","county":"Clare and Gilbert Valleys","state":"South Australia","ISO3166-2-lvl4":"AU-SA","country":"Australia","country_code":"au"}"#,
        );
        assert_eq!(s.street, "Hill River");
        assert_eq!(s.city, "Clare and Gilbert Valleys");
        assert_eq!(s.state, "SA");
    }

    #[test]
    fn pedestrian_street_fallback_and_missing_fields() {
        let s = one(r#"{"pedestrian":"Rundle Mall","country":"Australia","country_code":"au"}"#);
        assert_eq!(s.street, "Rundle Mall");
        assert_eq!(s.city, "");
        assert_eq!(s.state, "");
        assert_eq!(s.zip, "");
    }

    #[test]
    fn empty_results_and_duplicates() {
        assert!(parse_results("[]").unwrap().is_empty());
        let dup = r#"[{"display_name":"A","address":{"road":"X"}},{"display_name":"A","address":{"road":"X"}}]"#;
        assert_eq!(parse_results(dup).unwrap().len(), 1);
        let same_address = r#"[{"display_name":"1KW, 1, King William Street","address":{"house_number":"1","road":"King William Street"}},{"display_name":"BOC, 1, King William Street","address":{"house_number":"1","road":"King William Street"}}]"#;
        let kept = parse_results(same_address).unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].display_name, "1KW, 1, King William Street");
        assert!(parse_results("not json").is_err());
        let no_addr = r#"[{"display_name":"Somewhere"}]"#;
        assert_eq!(parse_results(no_addr).unwrap()[0].display_name, "Somewhere");
    }

    #[test]
    fn query_validation() {
        assert!(clean_query("").is_err());
        assert!(clean_query("   \n ").is_err());
        assert_eq!(
            clean_query("  1  King William St \n Adelaide ").unwrap(),
            "1 King William St Adelaide"
        );
        assert!(clean_query(&"a".repeat(301)).is_err());
    }

    /// Real request to Nominatim; run by hand with "cargo test -p rcontact-app -- --ignored live_".
    #[test]
    #[ignore]
    fn live_adelaide_lookup() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let found = rt
            .block_on(lookup_address(
                "1 King William St Adelaide".into(),
                Some("en".into()),
            ))
            .unwrap();
        println!("{found:#?}");
        let first = &found[0];
        assert_eq!(first.street, "1 King William Street");
        assert_eq!(first.state, "SA");
        assert_eq!(first.country, "Australia");
        let none = rt
            .block_on(lookup_address("zzqqxx nowhere 99999 qqzz".into(), None))
            .unwrap();
        assert!(none.is_empty());
    }

    #[test]
    fn rate_limit_spaces_requests() {
        let t = Instant::now() + Duration::from_secs(3600);
        assert_eq!(reserve_slot(t), Duration::ZERO);
        let wait = reserve_slot(t);
        assert_eq!(wait, MIN_INTERVAL);
        assert_eq!(reserve_slot(t + Duration::from_secs(5)), Duration::ZERO);
    }
}
