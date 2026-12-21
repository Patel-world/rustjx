use std::{fs, io, net::Ipv6Addr};

use serde::Deserialize;

use crate::{Result, error};

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub static_html: bool,
    pub static_paths: Vec<String>,
    pub i18n: Locales,
    pub markdown: Markdown,
    server: Server,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Markdown {
    pub enabled: bool,
    pub exclude: Vec<String>,
}

impl Default for Markdown {
    fn default() -> Self {
        Self {
            enabled: true,
            exclude: Vec::new(),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Locales {
    pub default_locale: Option<String>,
    pub supported_locales: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Server {
    host: Option<String>,
    port: Option<u16>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            static_html: true,
            static_paths: Vec::new(),
            i18n: Locales::default(),
            markdown: Markdown::default(),
            server: Server::default(),
        }
    }
}

impl Config {
    pub fn read() -> Result<Self> {
        let source = match fs::read_to_string(".rustjx.config") {
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            result => result?,
        };
        Self::parse(&source)
    }

    fn parse(source: &str) -> Result<Self> {
        let config: Self =
            toml::from_str(source).map_err(|e| error(format!(".rustjx.config: {e}")))?;
        for tag in config
            .i18n
            .default_locale
            .iter()
            .chain(&config.i18n.supported_locales)
        {
            if !tag.split('-').enumerate().all(|(i, part)| {
                (1..=8).contains(&part.len())
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit()))
            }) {
                return Err(error(format!(".rustjx.config: invalid locale tag {tag:?}")));
            }
        }
        for pattern in &config.markdown.exclude {
            if !pattern.starts_with('/') || pattern.contains(['\n', '\r']) {
                return Err(error(format!(
                    ".rustjx.config: markdown.exclude patterns must start with \"/\", got {pattern:?}"
                )));
            }
        }
        Ok(config)
    }

    pub fn address(&self) -> Result<String> {
        let host = self.server.host.as_deref().unwrap_or("127.0.0.1");
        let port = self.server.port.unwrap_or(3000);
        let bare = host
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(host);
        if bare.parse::<Ipv6Addr>().is_ok() {
            return Ok(format!("[{bare}]:{port}"));
        }
        let name = host.strip_suffix('.').unwrap_or(host);
        if name.len() > 253
            || !name.split('.').all(|label| {
                (1..=63).contains(&label.len())
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return Err(error(
                ".rustjx.config: server.host expects a hostname or IP address without a port",
            ));
        }
        Ok(format!("{host}:{port}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn markdown_defaults_and_validation() {
        let config = Config::parse("").unwrap();
        assert!(config.markdown.enabled && config.markdown.exclude.is_empty());
        let config =
            Config::parse("[markdown]\nenabled = false\nexclude = ['/admin/**']").unwrap();
        assert!(!config.markdown.enabled);
        assert_eq!(config.markdown.exclude, ["/admin/**"]);
        for source in [
            "[markdown]\nexclude = ['admin']",
            "[markdown]\nexclude = [\"/a\\nb\"]",
            "[markdown]\nunknown = true",
        ] {
            assert!(Config::parse(source).is_err(), "{source}");
        }
    }

    #[test]
    fn address_accepts_hostnames_and_ip_addresses() {
        let longest_label = "a".repeat(63);
        for (host, expected) in [
            ("app-server", "app-server:8080"),
            ("app.example.", "app.example.:8080"),
            ("192.0.2.1", "192.0.2.1:8080"),
            ("2001:db8::1", "[2001:db8::1]:8080"),
            ("[2001:db8::1]", "[2001:db8::1]:8080"),
            (longest_label.as_str(), &format!("{longest_label}:8080")),
        ] {
            let config = Config::parse(&format!("[server]\nhost = '{host}'\nport = 8080")).unwrap();
            assert_eq!(config.address().unwrap(), expected, "host: {host}");
        }
    }

    #[test]
    fn address_rejects_invalid_hostnames() {
        let too_long = "a".repeat(64);
        for host in [
            "",
            ".example",
            "app..example",
            "-app.example",
            "app-.example",
            "https://app.example",
            too_long.as_str(),
        ] {
            let config = Config::parse(&format!("[server]\nhost = '{host}'")).unwrap();
            assert!(config.address().is_err(), "accepted invalid host: {host:?}");
        }
    }

    #[test]
    fn address_and_language_tags() {
        assert!(Config::parse("").unwrap().static_html);
        assert!(!Config::parse("static_html = false").unwrap().static_html);
        assert_eq!(
            Config::parse("").unwrap().address().unwrap(),
            "127.0.0.1:3000"
        );
        let config = Config::parse(
            "[server]\nhost = '[::1]'\nport = 0\n[i18n]\nsupported_locales = ['pt-BR', 'es-419']",
        )
        .unwrap();
        assert_eq!(config.address().unwrap(), "[::1]:0");
        assert_eq!(config.i18n.supported_locales, ["pt-BR", "es-419"]);
        for source in [
            "[server]\nport=65536",
            "[unknown]",
            "[i18n]\ndefault_locale='en_US'",
        ] {
            assert!(Config::parse(source).is_err());
        }
        assert!(
            Config::parse("[server]\nhost='localhost:80'")
                .unwrap()
                .address()
                .is_err()
        );
    }
}
