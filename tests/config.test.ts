import { expect, test } from "bun:test";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { readConfig } from "../react/config";

test("the config file and its language settings are optional", async () => {
  const root = await mkdtemp(join(tmpdir(), "rustjx-config-"));
  const file = join(root, ".rustjx.config");
  try {
    expect(await readConfig(root)).toEqual({ address: "127.0.0.1:3000", defaultLocale: "en", supportedLocales: [] });
    await writeFile(file, '[i18n]\nsupported_locales = ["tr"]');
    expect(await readConfig(root)).toEqual({ address: "127.0.0.1:3000", defaultLocale: "en", supportedLocales: ["tr"] });
    await writeFile(file, '[i18n]\ndefault_locale = "tr"\nsupported_locales = ["en", "pt-BR"]');
    expect(await readConfig(root)).toEqual({ address: "127.0.0.1:3000", defaultLocale: "tr", supportedLocales: ["en", "pt-BR"] });
    for (const invalid of ['[i18n]\ndefault_locale =', 'i18n = 42', '[i18n]\ndefault_lcoale = "en"', '[i18n]\ndefault_locale = ""', '[i18n]\nsupported_locales = [4]']) {
      await writeFile(file, invalid);
      await expect(readConfig(root)).rejects.toThrow(".rustjx.config");
    }
  } finally {
    await rm(root, { force: true, recursive: true });
  }
});

test("listen host and port default independently and accept IPv6", async () => {
  const root = await mkdtemp(join(tmpdir(), "rustjx-server-"));
  const file = join(root, ".rustjx.config");
  try {
    for (const [settings, address] of [
      ['host = "localhost"', "localhost:3000"],
      ["port = 8080", "127.0.0.1:8080"],
      ['host = "::1"\nport = 0', "[::1]:0"],
      ['host = "[::1]"\nport = 65535', "[::1]:65535"],
    ]) {
      await writeFile(file, "[server]\n" + settings);
      expect((await readConfig(root)).address).toBe(address);
    }
    for (const settings of ['host = ""', 'host = "localhost:80"', 'host = "http://example.test"', 'port = "3000"', "port = -1", "port = 65536", "port = 1.5", "prot = 80"]) {
      await writeFile(file, "[server]\n" + settings);
      await expect(readConfig(root)).rejects.toThrow(".rustjx.config");
    }
  } finally {
    await rm(root, { force: true, recursive: true });
  }
});

test("the React build accepts the CLI's static HTML settings", async () => {
  const root = await mkdtemp(join(tmpdir(), "rustjx-config-"));
  const file = join(root, ".rustjx.config");
  try {
    await writeFile(file, [
      'static_html = false',
      'static_paths = ["/pricing", "/blog/hello"]',
      '[i18n]',
      'default_locale = "pt-BR"',
      '[server]',
      'port = 8080',
    ].join("\n"));
    expect(await readConfig(root)).toEqual({ address: "127.0.0.1:8080", defaultLocale: "pt-BR", supportedLocales: [] });

    await writeFile(file, 'static_html = false\nstatic_path = ["/pricing"]');
    await expect(readConfig(root)).rejects.toThrow("unknown setting static_path");

    await writeFile(file, 'static_html = true\nstatic_paths = []');
    expect(await readConfig(root)).toEqual({ address: "127.0.0.1:3000", defaultLocale: "en", supportedLocales: [] });

    await writeFile(file, 'static_html = "false"');
    await expect(readConfig(root)).rejects.toThrow(/\.rustjx\.config.*static_html/);

    await writeFile(file, 'static_paths = "/blog"');
    await expect(readConfig(root)).rejects.toThrow(/\.rustjx\.config.*static_paths/);

    await writeFile(file, 'static_paths = ["/blog", 2]');
    await expect(readConfig(root)).rejects.toThrow(/\.rustjx\.config.*static_paths/);
  } finally {
    await rm(root, { force: true, recursive: true });
  }
});
