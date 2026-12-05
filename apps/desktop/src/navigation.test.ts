import assert from "node:assert/strict";
import { volumeTrail } from "./navigation.ts";

const inside = volumeTrail("Library", ["SOUNDS", "BASS"]);
assert.deepEqual(
  inside.map((crumb) => crumb.label),
  ["Library", "ROOT", "SOUNDS", "BASS"],
);
assert.equal(inside[0].target, "folder");
assert.equal(inside[1].target, "root");
assert.equal(inside[3].target, 2);

assert.deepEqual(volumeTrail(null, []), [{ label: "ROOT", target: "root" }]);

console.log("navigation.test ok");
