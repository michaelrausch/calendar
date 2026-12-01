//! The forecast for the Today view, from Open-Meteo (no API key needed) for the
//! configured location. Cached for ten minutes; a stale forecast is served if
//! Open-Meteo can't be reached.

use std::time::{Duration, Instant};

use axum::{Json, extract::State};
use chrono_tz::Tz;
use serde_json::Value;

use crate::{config::Location, error::AppError, state::AppState};

const TTL: Duration = Duration::from_secs(600);
const FORECAST: &str = "https://api.open-meteo.com/v1/forecast";

/// Open-Meteo's forecast JSON as is: `current`, `hourly` and `daily` blocks,
/// with times as local wall-clock strings in the configured zone.
pub async fn weather(State(state): State<AppState>) -> Result<Json<Value>, AppError> {
    let loc = state.location.ok_or_else(|| {
        AppError::BadRequest("set [location] in the config to see the weather".into())
    })?;

    // Held across the fetch so concurrent requests share one call.
    let mut cache = state.weather.lock().await;
    if let Some((at, v)) = cache.as_ref()
        && at.elapsed() < TTL
    {
        return Ok(Json(v.clone()));
    }

    match fetch(&state.http, loc, state.timezone).await {
        Ok(v) => {
            *cache = Some((Instant::now(), v.clone()));
            Ok(Json(v))
        }
        Err(e) => match cache.as_ref() {
            Some((_, stale)) => {
                tracing::warn!(error = %e, "weather fetch failed; serving the cached forecast");
                Ok(Json(stale.clone()))
            }
            None => {
                // {:?} keeps reqwest's cause chain (DNS, TLS, timeout, HTTP status).
                tracing::error!(error = ?e, "could not fetch the weather from Open-Meteo");
                Err(AppError::Upstream("the weather service couldn't be reached".into()))
            }
        },
    }
}

async fn fetch(http: &reqwest::Client, loc: Location, tz: Tz) -> Result<Value, reqwest::Error> {
    http.get(FORECAST)
        .query(&[
            ("latitude", loc.latitude.to_string()),
            ("longitude", loc.longitude.to_string()),
            ("timezone", tz.name().to_owned()),
            ("forecast_days", "3".into()),
            (
                "current",
                "temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,is_day,wind_speed_10m,precipitation".into(),
            ),
            (
                "hourly",
                "temperature_2m,weather_code,precipitation_probability,is_day".into(),
            ),
            (
                "daily",
                "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,sunrise,sunset,uv_index_max".into(),
            ),
        ])
        .send()
        .await?
        .error_for_status()?
        .json::<Value>()
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Talks to the real Open-Meteo: `cargo test weather -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn fetches_a_live_forecast() {
        let http = reqwest::Client::new();
        let loc = Location {
            latitude: 51.5,
            longitude: -0.1,
        };
        let v = fetch(&http, loc, chrono_tz::Europe::London)
            .await
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert!(v["current"]["temperature_2m"].is_number());
        assert_eq!(v["daily"]["time"].as_array().unwrap().len(), 3);
    }
}
