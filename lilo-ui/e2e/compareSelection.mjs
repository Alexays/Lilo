import { chromium } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { stdout } from "node:process";
import { once } from "node:events";
import { setTimeout as wait } from "node:timers/promises";

const html = readFileSync("crates/lilo-app/examples/pages/selection.html");
const server = createServer((_, response) => {
	response.writeHead(200, { "Content-Type": "text/html", Connection: "close" });
	response.end(html);
}).listen(0, "127.0.0.1");
await once(server, "listening");
try {
	for (let pair = 0; pair < 3; pair++) {
		const output = execFileSync("make", ["app-rs", "LILO_MEASURE=selection"], {
			encoding: "utf8", stdio: ["ignore", "pipe", "inherit"],
		});
		const result = output.split("\n").find(line => line.startsWith("selection "));
		if (!result) throw Error("No Lilo result");
		stdout.write(`Lilo ${result}\n`);
		const [, width, height, deviceScaleFactor] = result.split(" ").map(Number);
		const browser = await chromium.launch({ channel: "chrome", headless: false });
		try {
			const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor });
			await page.goto(`http://127.0.0.1:${server.address().port}/`);
			await page.bringToFront();
			await wait(8500);
			const title = await page.title();
			if (!title.startsWith(`selection ${width} ${height} ${deviceScaleFactor} `))
				throw Error(`Incomplete or mismatched Chrome result: ${title}`);
			stdout.write(`Chrome ${browser.version()} ${title}\n`);
		} finally {
			await browser.close();
		}
	}
} finally {
	server.close();
}
