//! Management downloads use authenticated HTTPS. Only literal loopback
//! endpoints may use HTTP, and those never pass through a proxy.
use super::{ApiError, AppState, Duration, StatusCode};
use reqwest::{redirect::Policy, Response, Url};
use serde_json::Value;

const INSECURE: &str = "外部订阅必须使用 HTTPS，仅本机回环地址允许 HTTP";
const REDIRECT: &str = "订阅跳转已被拦截，请使用服务商提供的最终 HTTPS 链接";
const PROXY: &str = "订阅代理不可用，请检查本机代理端口或代理地址";
const FAILED: &str = "订阅连接失败，请检查网络、证书和订阅地址";
const TOO_LARGE: &str = "订阅内容超过 32 MiB，已停止下载";
const COMPRESSION: &str = "订阅压缩格式不支持或内容已损坏";

fn local(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    }
}

pub(super) fn source(input: &str) -> Result<Url, ApiError> {
    Url::parse(input.trim())
        .ok()
        .filter(|url| {
            url.has_host()
                && url.username().is_empty()
                && url.password().is_none()
                && (url.scheme() == "https" || (url.scheme() == "http" && local(url)))
        })
        .ok_or((StatusCode::BAD_REQUEST, INSECURE.into()))
}

fn same_origin(first: &Url, target: &Url) -> bool {
    first.origin() == target.origin() && target.username().is_empty() && target.password().is_none()
}

pub(super) async fn fetch_subscription(
    state: &AppState,
    input: &str,
    option: Option<&Value>,
) -> Result<Response, ApiError> {
    let url = source(input)?;
    let field = |k: &str| option.and_then(|o| o.get(k));
    let flag = |k: &str| field(k).and_then(Value::as_bool) == Some(true);
    let seconds = field("timeout_seconds")
        .and_then(Value::as_u64)
        .filter(|n| *n > 0)
        .unwrap_or(30)
        .min(300);
    let agent = field("user_agent")
        .and_then(Value::as_str)
        .unwrap_or("clash-verge/v2.6.1");
    let mut client = reqwest::Client::builder()
        .min_tls_version(reqwest::tls::Version::TLS_1_2)
        .timeout(Duration::from_secs(seconds))
        .referer(false)
        .redirect(Policy::custom(|attempt| {
            let history = attempt.previous();
            if history.len() <= 5
                && history
                    .first()
                    .is_some_and(|first| same_origin(first, attempt.url()))
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }));
    // Never honor the legacy certificate bypass. A proxy explicitly requested
    // for a remote subscription must be used for the very first request.
    let via_proxy = flag("with_proxy") || flag("self_proxy");
    if local(&url) {
        if via_proxy {
            return Err((StatusCode::BAD_REQUEST, "本机回环订阅不能使用代理".into()));
        }
        client = client.no_proxy();
    } else if via_proxy {
        let explicit = field("proxy_url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && flag("with_proxy"));
        let proxy = if let Some(raw) = explicit {
            let proxy = Url::parse(raw)
                .ok()
                .filter(|u| u.scheme() == "https" || (u.scheme() == "http" && local(u)))
                .ok_or((StatusCode::BAD_REQUEST, PROXY.to_owned()))?;
            reqwest::Proxy::all(proxy)
        } else {
            let config = state.config.read().await;
            let port = config
                .mixed_port
                .filter(|p| *p > 0)
                .or((config.port > 0).then_some(config.port))
                .ok_or((StatusCode::BAD_REQUEST, PROXY.to_owned()))?;
            if state.meow.lock().await.status() != super::Status::Running {
                return Err((StatusCode::SERVICE_UNAVAILABLE, PROXY.into()));
            }
            reqwest::Proxy::all(format!("http://127.0.0.1:{port}"))
        }
        .map_err(|_| (StatusCode::BAD_REQUEST, PROXY.to_owned()))?;
        client = client.no_proxy().proxy(proxy);
    }
    let response = client
        .build()
        .map_err(|_| (StatusCode::BAD_GATEWAY, FAILED.to_owned()))?
        .get(url)
        .header(reqwest::header::ACCEPT_ENCODING, "gzip")
        .header(reqwest::header::USER_AGENT, agent)
        .send()
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, FAILED.to_owned()))?;
    if response.status().is_redirection() {
        return Err((StatusCode::BAD_GATEWAY, REDIRECT.into()));
    }
    Ok(response)
}

pub(super) async fn read_body(mut response: Response) -> Result<Vec<u8>, ApiError> {
    let mut encodings = response
        .headers()
        .get_all(reqwest::header::CONTENT_ENCODING)
        .iter();
    let gzip = match encodings.next() {
        None => false,
        Some(v) if v.as_bytes().eq_ignore_ascii_case(b"identity") => false,
        Some(v)
            if v.as_bytes().eq_ignore_ascii_case(b"gzip")
                || v.as_bytes().eq_ignore_ascii_case(b"x-gzip") =>
        {
            true
        }
        _ => return Err((StatusCode::BAD_GATEWAY, COMPRESSION.into())),
    };
    if encodings.next().is_some() {
        return Err((StatusCode::BAD_GATEWAY, COMPRESSION.into()));
    }
    let limit = super::PROFILE_BODY_LIMIT;
    let size = response.content_length().unwrap_or_default();
    if size > limit as u64 {
        return Err((StatusCode::PAYLOAD_TOO_LARGE, TOO_LARGE.into()));
    }
    let mut bytes = Vec::with_capacity(size.min(256 * 1024) as usize);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, FAILED.to_owned()))?
    {
        if chunk.len() > limit - bytes.len() {
            return Err((StatusCode::PAYLOAD_TOO_LARGE, TOO_LARGE.into()));
        }
        bytes.extend_from_slice(&chunk);
    }
    if gzip {
        return tokio::task::spawn_blocking(move || unpack_gzip(&bytes, limit))
            .await
            .map_err(super::internal_error)?;
    }
    Ok(bytes)
}

fn unpack_gzip(bytes: &[u8], limit: usize) -> Result<Vec<u8>, ApiError> {
    use std::io::Read;
    // Bound the total across all members. Read through the trailer so truncated
    // or corrupt downloads cannot replace the previous profile with a prefix.
    let mut output = Vec::new();
    flate2::read::MultiGzDecoder::new(bytes)
        .take(limit as u64 + 1)
        .read_to_end(&mut output)
        .map_err(|_| (StatusCode::BAD_GATEWAY, COMPRESSION.to_owned()))?;
    if output.len() > limit {
        return Err((StatusCode::PAYLOAD_TOO_LARGE, TOO_LARGE.into()));
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gzip_checks_total_size_and_trailers() {
        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(b"ab").unwrap();
        let member = gz.finish().unwrap();
        let mut data = member.repeat(2);
        assert_eq!(unpack_gzip(&data, 4).unwrap(), b"abab");
        assert_eq!(
            unpack_gzip(&data, 3).unwrap_err().0,
            StatusCode::PAYLOAD_TOO_LARGE
        );
        data.pop();
        assert_eq!(
            unpack_gzip(&data, 4).unwrap_err().0,
            StatusCode::BAD_GATEWAY
        );
    }
    #[test]
    fn external_http_and_redirect_downgrades_are_rejected() {
        for url in [
            "http://example.test/sub",
            "http://192.168.0.1/x",
            "http://127.0.0.1.example.test",
            "https://user:pass@example.test/x",
            "file:///test",
        ] {
            assert!(source(url).is_err());
        }
        for url in [
            "http://127.0.0.1:8080/profile",
            "http://[::1]:8080/profile",
            "https://example.test",
        ] {
            assert!(source(url).is_ok());
        }
        let origin = source("https://example.test/start?token=fixture").unwrap();
        assert!(same_origin(&origin, &origin.join("/finish").unwrap()));
        for target in [
            "http://example.test",
            "https://another.test",
            "https://example.test:7443",
            "https://user@example.test",
            "http://127.0.0.1/",
        ] {
            assert!(!same_origin(&origin, &Url::parse(target).unwrap()));
        }
    }
}
