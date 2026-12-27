//! Controlled retries for read-only requests: a few attempts with a growing pause, never an endless loop.
//! Only failures that may pass by themselves are retried (time-outs, dropped connections, HTTP 5xx, and HTTP 429 when
//! the server says how long to wait). A refusal (4xx) is returned at once: repeating it would only annoy the server.
use reqwest::{RequestBuilder, StatusCode};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Attempts per request, the first one included.
pub const ATTEMPTS: u32 = 3;
/// A longer `Retry-After` is not waited for: the run fails with an explanation and the scheduler comes back later.
const MAX_WAIT: Duration = Duration::from_secs(30);

/// Pause before attempt `n + 1` (n = 1, 2, …): base, 3×base, 9×base…
pub fn backoff(base: Duration, n: u32) -> Duration {
    base.saturating_mul(3u32.saturating_pow(n.saturating_sub(1))).min(MAX_WAIT)
}

fn wait_after(status: StatusCode, retry_after: Option<u64>, base: Duration, n: u32) -> Option<Duration> {
    match status.as_u16() {
        500 | 502 | 503 | 504 | 429 => match retry_after {
            Some(s) if Duration::from_secs(s) <= MAX_WAIT => Some(Duration::from_secs(s).max(backoff(base, n))),
            Some(_) => None,
            // 429 without a hint is a refusal, not an invitation to try again
            None => (status != StatusCode::TOO_MANY_REQUESTS).then(|| backoff(base, n)),
        },
        _ => None,
    }
}

/// Send the request `build` makes and read the whole body; `(status, body)` of the last attempt.
pub async fn fetch(base: Duration, build: impl Fn() -> RequestBuilder) -> Result<(StatusCode, String), reqwest::Error> {
    let mut n = 1;
    loop {
        let got = async {
            let r = build().send().await?;
            let status = r.status();
            let after = r.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
            Ok::<_, reqwest::Error>((status, after, r.text().await?))
        }
        .await;
        let pause = match &got {
            Ok((s, after, _)) => wait_after(*s, *after, base, n),
            Err(e) => (e.is_timeout() || e.is_connect() || e.is_request() || e.is_body() || e.is_decode()).then(|| backoff(base, n)),
        };
        match pause {
            Some(p) if n < ATTEMPTS => {
                tracing::info!("request failed (attempt {n} of {ATTEMPTS}), next try in {:.1} s", p.as_secs_f64());
                tokio::time::sleep(p).await;
                n += 1;
            }
            _ => return got.map(|(s, _, b)| (s, b)),
        }
    }
}

tokio::task_local! {
    /// Set around background loading: its requests let everything the user waits for go first.
    static BACKGROUND: ();
}

/// Run `f` so that its requests give way to all others, see [`Pace::turn`].
pub async fn in_background<F: Future>(f: F) -> F::Output {
    BACKGROUND.scope((), f).await
}

/// Keeps a minimum gap between requests to one site.
#[derive(Default)]
pub struct Pace(Mutex<HashMap<String, Instant>>);

impl Pace {
    /// Wait for this request's turn. The slot is reserved at once, so parallel callers queue up behind each other.
    /// Background loading reserves nothing: it takes a slot only when one is free right now.
    pub async fn turn(&self, site: &str, gap: Duration) {
        while BACKGROUND.try_with(|_| ()).is_ok() {
            let wait = {
                let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
                let now = Instant::now();
                match m.get(site).map(|last| *last + gap).filter(|at| *at > now) {
                    Some(at) => at - now,
                    None => {
                        m.insert(site.to_string(), now);
                        return;
                    }
                }
            };
            tokio::time::sleep(wait).await;
        }
        let wait = {
            let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            let at = m.get(site).map_or(now, |last| (*last + gap).max(now));
            m.insert(site.to_string(), at);
            at - now
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};

    const FAST: Duration = Duration::from_millis(5);

    #[test]
    fn pauses_grow_and_are_bounded() {
        let b = Duration::from_secs(2);
        assert_eq!((backoff(b, 1), backoff(b, 2), backoff(b, 3), backoff(b, 40)), (b, b * 3, b * 9, MAX_WAIT));
        assert!(wait_after(StatusCode::BAD_REQUEST, None, b, 1).is_none() && wait_after(StatusCode::NOT_FOUND, Some(1), b, 1).is_none());
        assert_eq!(wait_after(StatusCode::TOO_MANY_REQUESTS, None, b, 1), None);
        assert_eq!(wait_after(StatusCode::TOO_MANY_REQUESTS, Some(7), b, 1), Some(Duration::from_secs(7)));
        assert_eq!(wait_after(StatusCode::TOO_MANY_REQUESTS, Some(3600), b, 1), None, "an hour is not waited for");
    }

    #[tokio::test]
    async fn a_passing_failure_is_retried_and_a_refusal_is_not() {
        let srv = MockServer::start().await;
        Mock::given(path("/flaky")).respond_with(ResponseTemplate::new(503)).up_to_n_times(2).mount(&srv).await;
        Mock::given(path("/flaky")).respond_with(ResponseTemplate::new(200).set_body_string("ok")).expect(1).mount(&srv).await;
        Mock::given(path("/dead")).respond_with(ResponseTemplate::new(500)).expect(ATTEMPTS as u64).mount(&srv).await;
        Mock::given(path("/no")).respond_with(ResponseTemplate::new(403)).expect(1).mount(&srv).await;
        let c = reqwest::Client::new();
        let get = |p: &str| { let u = format!("{}{p}", srv.uri()); let c = c.clone(); move || c.get(&u) };
        assert_eq!(fetch(FAST, get("/flaky")).await.unwrap(), (StatusCode::OK, "ok".to_string()));
        assert_eq!(fetch(FAST, get("/dead")).await.unwrap().0, 500);
        assert_eq!(fetch(FAST, get("/no")).await.unwrap().0, 403);
    }

    #[tokio::test]
    async fn time_outs_end_after_the_last_attempt() {
        let srv = MockServer::start().await;
        Mock::given(path("/slow")).respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5))).expect(ATTEMPTS as u64).mount(&srv).await;
        let c = reqwest::Client::builder().timeout(Duration::from_millis(60)).build().unwrap();
        let u = format!("{}/slow", srv.uri());
        let e = tokio::time::timeout(Duration::from_secs(3), fetch(FAST, || c.get(&u))).await.expect("bounded").unwrap_err();
        assert!(e.is_timeout());
    }

    #[tokio::test]
    async fn requests_to_one_site_are_spaced_out() {
        let p = Pace::default();
        let t = Instant::now();
        p.turn("a", Duration::from_millis(60)).await;
        p.turn("b", Duration::from_millis(60)).await;
        assert!(t.elapsed() < Duration::from_millis(40));
        p.turn("a", Duration::from_millis(60)).await;
        assert!(t.elapsed() >= Duration::from_millis(55));
    }

    #[tokio::test]
    async fn background_loading_gives_way() {
        let p = Pace::default();
        let gap = Duration::from_millis(200);
        p.turn("a", gap).await;
        let t = Instant::now();
        let order = Mutex::new(vec![]);
        let step = |name: &'static str| {
            let (p, order) = (&p, &order);
            async move {
                p.turn("a", gap).await;
                order.lock().unwrap().push((name, t.elapsed()));
            }
        };
        // the background one asks first and still goes last
        tokio::join!(in_background(step("loader")), step("card"), step("sellers"));
        let got = order.into_inner().unwrap();
        assert_eq!(got.iter().map(|x| x.0).collect::<Vec<_>>(), ["card", "sellers", "loader"]);
        assert!(got.windows(2).all(|w| w[1].1 - w[0].1 >= Duration::from_millis(150)), "the gap is kept: {got:?}");
    }
}
