import { expect, test } from "bun:test";
import { discoverViews, fileRoute, registerView } from "../react/routes";

test("equivalent dynamic routes report both files, while different matchers coexist", () => {
  const sources = new Map<string, string>();
  for (const dir of ["blog/[id]/edit", "blog/static/edit", "blog/[slug]/view", "blog/{id}/edit"]) {
    registerView(sources, fileRoute(dir), dir + "/page.tsx");
  }
  expect(() => registerView(sources, fileRoute("blog/[slug]/edit"), "blog/[slug]/edit/page.tsx"))
    .toThrow("app/blog/[id]/edit/page.tsx and app/blog/[slug]/edit/page.tsx");
});

test("file routes preserve parameter syntax and encode literal browser path segments", () => {
  expect(fileRoute("release notes/[id]")).toBe("/release%20notes/{id}");
  expect(fileRoute("café/#100%?")).toBe("/caf%C3%A9/%23100%25%3F");
  expect(fileRoute("blog/{slug}")).toBe("/blog/%7Bslug%7D");
  expect(fileRoute("a\tb/c\rd/e\nf")).toBe("/a%09b/c%0Dd/e%0Af");
  expect(fileRoute("team/@docs")).toBe("/team/@docs");
});

test("file routes identify the invalid parameter segment", () => {
  for (const [path, segment] of [
    ["[]", "[]"],
    ["[123]", "[123]"],
    ["blog/[user-id]/edit", "[user-id]"],
  ]) {
    expect(() => fileRoute(path)).toThrow("Invalid route parameter: " + segment);
  }
});

test("file routes allow leading underscores and non-leading digits in parameters", () => {
  expect(fileRoute("[_id]")).toBe("/{_id}");
  expect(fileRoute("blog/[user2]/edit")).toBe("/blog/{user2}/edit");
});

test("Windows and POSIX scans build the same nested route and layout tree", () => {
  const paths = ["layout.tsx", "blog/layout.tsx", "blog/[slug]/page.tsx"];
  const expected = [
    { route: "/blog/{slug}", file: paths[2], layouts: [paths[1], paths[0]] },
    { route: "#not-found", layouts: [paths[0]] },
  ];
  expect(discoverViews(paths, "/")).toEqual(expected);
  expect(discoverViews(paths, "\\")).toEqual(expected);
  expect(discoverViews(paths.map(path => path.replaceAll("/", "\\")), "\\")).toEqual(expected);
  expect(discoverViews(["a\\b/page.tsx"], "/")[0].route).toBe("/a%5Cb");
});

test("a custom not-found view inherits the root layout only", () => {
  const files = ["not-found.tsx", "layout.tsx", "blog/layout.tsx", "blog/page.tsx"];
  const notFound = discoverViews(files, "/").filter(view => view.route === "#not-found");

  expect(notFound).toEqual([
    { route: "#not-found", file: "not-found.tsx", layouts: ["layout.tsx"] },
  ]);
});

test("a custom not-found view can have no root layout", () => {
  const files = ["not-found.tsx", "blog/layout.tsx", "blog/page.tsx"];
  const notFound = discoverViews(files, "/").filter(view => view.route === "#not-found");

  expect(notFound).toEqual([
    { route: "#not-found", file: "not-found.tsx", layouts: [] },
  ]);
});
