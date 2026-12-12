import { spawn, execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { once } from "node:events";
import { existsSync } from "node:fs";
export const root = fileURLToPath(new URL("../", import.meta.url));
export async function demo() {
  const bin = root + "target/debug/branchsync-demo";
  if (!existsSync(bin))
    execFileSync("cargo", ["build", "-p", "branchsync-demo"], { cwd: root });
  const proc = spawn(bin, ["127.0.0.1:0"], {
    stdio: ["ignore", "pipe", "inherit"],
  });
  const exit = once(proc, "exit");
  try {
    const [line] = await Promise.race([
      once(proc.stdout, "data"),
      exit.then(() => {
        throw Error("demo exited");
      }),
    ]);
    const base = line
      .toString()
      .trim()
      .match(/http:\/\/\S+/)[0];
    return {
      base,
      async stop() {
        proc.kill();
        await exit;
      },
    };
  } catch (e) {
    proc.kill();
    throw e;
  }
}
