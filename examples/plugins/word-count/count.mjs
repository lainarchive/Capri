import { realpath, readFile } from "node:fs/promises";
import path from "node:path";

let input = "";
for await (const chunk of process.stdin) input += chunk;
const { path: relativePath } = JSON.parse(input);
if (typeof relativePath !== "string" || path.isAbsolute(relativePath)) {
  throw new Error("A project-relative file path is required.");
}
const root = await realpath(process.cwd());
const file = await realpath(path.resolve(root, relativePath));
if (file !== root && !file.startsWith(root + path.sep)) {
  throw new Error("The requested file is outside the project folder.");
}
const text = await readFile(file, "utf8");
const words = text.match(/\S+/gu) ?? [];
process.stdout.write(JSON.stringify({ path: relativePath, words: words.length }));
