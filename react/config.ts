import { readFile } from "node:fs/promises";
import { isIP } from "node:net";
import { join } from "node:path";

function localeTag(value: unknown, key: string): string {
  if (typeof value !== "string" || !/^[A-Za-z]{1,8}(?:-[A-Za-z0-9]{1,8})*$/.test(value)) {
    throw new Error(`.rustjx.config: ${key} expects a language tag such as "en" or "pt-BR"`);
  }
  return value;
}

function table(config: object, section: string, keys: string[]): Record<string, unknown> {
  const value = (config as Record<string, unknown>)[section];
  if (value === undefined) return {};
  if (value === null || typeof value !== "object" || Array.isArray(value) || value instanceof Date) {
    throw new Error(`.rustjx.config: expected a [${section}] table`);
  }
  for (const key of Object.keys(value)) {
    if (!keys.includes(key)) throw new Error(`.rustjx.config: unknown setting ${section}.${key}`);
  }
  return value as Record<string, unknown>;
}

function serverAddress(server: Record<string, unknown>): string {
  const host = server.host ?? "127.0.0.1";
  const port = server.port ?? 3000;
  if (typeof port !== "number" || !Number.isInteger(port) || port < 0 || port > 65535) {
    throw new Error(".rustjx.config: server.port expects an integer from 0 to 65535");
  }
  if (typeof host === "string") {
    const bare = host.startsWith("[") && host.endsWith("]") ? host.slice(1, -1) : host;
    if (isIP(bare) === 6) return `[${bare}]:${port}`;
    const name = host.endsWith(".") ? host.slice(0, -1) : host;
    if (isIP(host) === 4 || (name.length <= 253 && name.split(".").every(
      part => /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/i.test(part),
    ))) return `${host}:${port}`;
  }
  throw new Error(".rustjx.config: server.host expects a hostname or IP address without a port");
}

export async function readConfig(root: string) {
  let source: string;
  try {
    source = await readFile(join(root, ".rustjx.config"), "utf8");
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error;
    source = "";
  }

  let config: object;
  try {
    config = Bun.TOML.parse(source);
  } catch (error) {
    throw new Error(`.rustjx.config: invalid TOML (${error})`);
  }
  const knownSettings = ["i18n", "server", "static_html", "static_paths"];
  for (const key of Object.keys(config)) {
    if (!knownSettings.includes(key)) throw new Error(`.rustjx.config: unknown setting ${key}`);
  }
  const raw = config as Record<string, unknown>;
  if ("static_html" in raw && typeof raw.static_html !== "boolean") {
    throw new Error(".rustjx.config: static_html expects a boolean");
  }
  if ("static_paths" in raw) {
    if (!Array.isArray(raw.static_paths) || !raw.static_paths.every(value => typeof value === "string")) {
      throw new Error(".rustjx.config: static_paths expects an array of strings");
    }
  }
  const i18n = table(config, "i18n", ["default_locale", "supported_locales"]);
  const server = table(config, "server", ["host", "port"]);
  const supported = "supported_locales" in i18n ? i18n.supported_locales : [];
  if (!Array.isArray(supported)) throw new Error(".rustjx.config: i18n.supported_locales expects an array");
  return {
    address: serverAddress(server),
    defaultLocale: localeTag("default_locale" in i18n ? i18n.default_locale : "en", "i18n.default_locale"),
    supportedLocales: supported.map(value => localeTag(value, "i18n.supported_locales")),
  };
}
