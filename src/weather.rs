use serde_json::Value;
mod query;
pub use query::Query;

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub name: String,
    pub region: String,
    pub lat: f64,
    pub lon: f64,
}
impl Place {
    pub fn valid(&self) -> bool {
        (-90.0..=90.0).contains(&self.lat) && (-180.0..=180.0).contains(&self.lon)
    }
    pub fn url(&self) -> String {
        format!(
            "https://api.open-meteo.com/v1/forecast?current=temperature_2m,apparent_temperature,weather_code,wind_speed_10m,is_day&hourly=temperature_2m,weather_code,is_day&forecast_hours=6&wind_speed_unit=ms&timezone=auto&latitude={:.2}&longitude={:.2}",
            self.lat, self.lon
        )
    }
}

pub fn escape(s: &str) -> String {
    let mut result = String::new();
    for c in s.bytes() {
        if c.is_ascii_alphanumeric() || b"-._~".contains(&c) {
            result.push(c as char);
        } else {
            use std::fmt::Write;
            let _ = write!(result, "%{c:02X}");
        }
    }
    result
}

pub fn search_url(query: &str) -> String {
    format!(
        "https://geocoding-api.open-meteo.com/v1/search?language=ru&format=json&count=15&name={}",
        escape(query.trim())
    )
}
pub fn places(v: &Value) -> Vec<Place> {
    let mut results = Vec::new();
    for city in v["results"].as_array().into_iter().flatten() {
        let (Some(name), Some(lat), Some(lon)) = (
            city["name"].as_str(),
            city["latitude"].as_f64(),
            city["longitude"].as_f64(),
        ) else {
            continue;
        };
        let mut region = vec![];
        for s in ["admin1", "country"]
            .iter()
            .filter_map(|k| city[*k].as_str())
        {
            if !s.is_empty() && name != s && !region.contains(&s) {
                region.push(s);
            }
        }
        let p = Place {
            name: name.into(),
            region: region.join(", "),
            lat,
            lon,
        };
        if !name.trim().is_empty()
            && p.valid()
            && !results
                .iter()
                .any(|q: &Place| q.name == name && q.region == p.region)
        {
            results.push(p);
            if results.len() == 5 {
                break;
            }
        }
    }
    results
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Issue {
    NoLocation,
    Unavailable,
}

pub(crate) fn temperature(value: i32) -> String {
    match value.cmp(&0) {
        std::cmp::Ordering::Greater => format!("+{value}°"),
        std::cmp::Ordering::Less => format!("−{}°", value.unsigned_abs()),
        std::cmp::Ordering::Equal => "0°".into(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sky {
    Clear,
    Cloudy,
    Overcast,
    Fog,
    Rain,
    Snow,
    Storm,
}

impl Sky {
    fn from_code(n: i64) -> Self {
        match n {
            0 | 1 => Self::Clear,
            2 => Self::Cloudy,
            3 => Self::Overcast,
            45 | 48 => Self::Fog,
            71..=77 | 85 | 86 => Self::Snow,
            95.. => Self::Storm,
            _ => Self::Rain,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Clear => "Ясно",
            Self::Cloudy => "Облачно",
            Self::Overcast => "Пасмурно",
            Self::Fog => "Туман",
            Self::Rain => "Дождь",
            Self::Snow => "Снег",
            Self::Storm => "Гроза",
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Hour {
    pub at: u8,
    pub degrees: i32,
    pub sky: Sky,
    pub night: bool,
}
#[derive(Debug, Clone)]
pub struct Forecast {
    pub now: Hour,
    pub feels: i32,
    pub wind: i32,
    pub hours: Vec<Hour>,
}
impl Forecast {
    pub fn parse(data: &Value) -> Option<Self> {
        fn whole(v: &Value) -> Option<i32> {
            Some(v.as_f64()?.round() as i32)
        }
        fn hour(t: &Value, temp: &Value, code: &Value, day: &Value) -> Option<Hour> {
            let at = t
                .as_str()?
                .split_once('T')?
                .1
                .get(..2)?
                .parse::<u8>()
                .ok()?;
            (at < 24).then_some(Hour {
                at,
                degrees: whole(temp)?,
                sky: Sky::from_code(code.as_i64()?),
                night: day.as_i64()? == 0,
            })
        }
        let c = &data["current"];
        let h = &data["hourly"];
        let now = hour(
            &c["time"],
            &c["temperature_2m"],
            &c["weather_code"],
            &c["is_day"],
        )?;
        let hours = (1..h["time"].as_array()?.len().min(6))
            .map(|i: usize| {
                hour(
                    &h["time"][i],
                    &h["temperature_2m"][i],
                    &h["weather_code"][i],
                    &h["is_day"][i],
                )
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            now,
            feels: whole(&c["apparent_temperature"])?,
            wind: whole(&c["wind_speed_10m"])?,
            hours,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn weather_is_rounded_and_search_deduplicates() {
        let p =
            json!({"name":"Город","country":"Область","latitude":12.34567,"longitude":-23.4158});
        let list = places(&json!({"results":[p,p,{"name":"X","latitude":99,"longitude":0}]}));
        assert_eq!(list.len(), 1);
        assert!(list[0].url().ends_with("latitude=12.35&longitude=-23.42"));
        assert_eq!(escape("ё +&"), "%D1%91%20%2B%26");
    }
    #[test]
    fn five_hours_after_current_roll_over_midnight() {
        let data = json!({"current":{"time":"2026-12-18T22:30","temperature_2m":-2.5,"weather_code":71,"is_day":0,"apparent_temperature":-6,"wind_speed_10m":3.8},
        "hourly":{"time":["T22","T23","T00","T01","T02","T03"],"temperature_2m":[-2,-1,0,1,0,-1],"is_day":[0,0,0,0,0,0],"weather_code":[71,71,1,2,3,95]}});
        let f = Forecast::parse(&data).unwrap();
        assert_eq!(
            (f.now.degrees, f.hours.len(), f.hours[1].at, f.hours[4].sky),
            (-3, 5, 0, Sky::Storm)
        );
        assert!(Forecast::parse(&json!({})).is_none());
        let mut short = data;
        short["hourly"]["time"] = json!(["T22", "T23", "T00"]);
        let report = Forecast::parse(&short).unwrap();
        assert_eq!(temperature(report.now.degrees), "−3°");
        assert_eq!(
            report
                .hours
                .iter()
                .map(|h| (h.at, temperature(h.degrees)))
                .collect::<Vec<_>>(),
            [(23, "−1°".into()), (0, "0°".into())]
        );
        assert_eq!(temperature(2), "+2°");
        short["hourly"]["is_day"] = json!([0]);
        assert!(Forecast::parse(&short).is_none());
    }
}
