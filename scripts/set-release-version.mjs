import { readFileSync, writeFileSync } from "node:fs";

// Only run in the disposable Actions checkout. The tag is the version source.
const tag =
  process.argv[2] || "v" + readJson("src-tauri/tauri.conf.json").version;
const number = /(?:0|[1-9]\d*)/.source;
const part = "(?:" + number + "|[0-9A-Za-z-]*[A-Za-z-][0-9A-Za-z-]*)";
const pattern = new RegExp(
  "^v" +
    [number, number, number].join("\\.") +
    "(?:-" +
    part +
    "(?:\\." +
    part +
    ")*)?$",
);
if (!pattern.test(tag)) {
  throw new Error("Expected a version tag like v1.2.3 or v1.2.3-rc.1");
}
const version = tag.slice(1);

function readJson(file) {
  return JSON.parse(readFileSync(file, "utf8"));
}

for (const file of [
  "package.json",
  "package-lock.json",
  "src-tauri/tauri.conf.json",
]) {
  const data = readJson(file);
  data.version = version;
  if (file === "package-lock.json") data.packages[""].version = version;
  writeFileSync(file, JSON.stringify(data, null, 2) + "\n");
}

for (const file of ["src-tauri/Cargo.toml", "src-tauri/Cargo.lock"]) {
  const manifest = readFileSync(file, "utf8");
  const entry = /^(name = "rustbox"\r?\nversion = ")[^"]+(")/m;
  if (!entry.test(manifest))
    throw new Error("Missing rustbox entry in " + file);
  writeFileSync(
    file,
    manifest.replace(entry, (_, prefix, suffix) => prefix + version + suffix),
  );
}
console.log("Building RustBox " + tag);
