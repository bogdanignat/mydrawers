import assert from "node:assert/strict";
import { beforeEach, mock, test } from "node:test";
import worker, { MyDrawers } from "../src/index.ts";
import { MAX_REQUEST_MS } from "../src/open-requests.ts";

const ENV = {
  MYDRAWERS_PUBLIC_URL: "https://notes.example.com",
  LITESTREAM_BUCKET: "notes",
  LITESTREAM_ENDPOINT: "https://s3.example.com",
  LITESTREAM_REGION: "auto",
  LITESTREAM_PATH: "mydrawers",
  LITESTREAM_ACCESS_KEY_ID: "id",
  LITESTREAM_SECRET_ACCESS_KEY: "key",
  MYDRAWERS_MODULES: "notes",
  GOOGLE_CLIENT_ID: "",
};

/** Records what happens to it, in order. */
class FakeContainer {
  images = { app: "image@new" };
  running = false;
  crashes = false;
  events: string[] = [];
  env?: Record<string, string>;
  #image = "";
  #exited = Promise.withResolvers<void>();

  start({ image, env }: { image: string; env: Record<string, string> }) {
    assert.ok(!this.running, "started twice");
    this.events.push(`start ${image}`);
    this.env = env;
    this.#image = image;
    this.running = !this.crashes;
    this.#exited = Promise.withResolvers();
  }
  signal(signal: number) {
    this.events.push(`signal ${signal}`);
    setTimeout(() => {
      this.events.push("exit");
      this.running = false;
      this.#exited.resolve();
    }, 20);
  }
  inspect = async () => ({ image: this.#image });
  monitor = () => this.#exited.promise;
  setInactivityTimeout = async () => {};
  getTcpPort = () => ({ fetch: async (request: Request | string) => this.#answer(request) });

  #answer(request: Request | string) {
    const { pathname } = new URL(typeof request === "string" ? request : request.url);
    if (pathname === "/healthz") return new Response("ok");
    this.events.push(pathname);
    if (pathname !== "/stream") return new Response("page");
    return new Response(new ReadableStream({ start: (stream) => stream.enqueue(new Uint8Array(1)) }));
  }
}

let container: FakeContainer;
let alarms: number;

function create(env: object = ENV) {
  const storage = { setAlarm: async () => void alarms++ };
  const ctx = { container, storage, blockConcurrencyWhile: (run: () => unknown) => run() };
  return new MyDrawers(ctx as never, env as never);
}

const get = (app: MyDrawers, path: string) => app.fetch(new Request(`https://notes.example.com${path}`));

/** The end of a body is noticed a moment after the client has read it. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 10));

beforeEach(() => {
  container = new FakeContainer();
  alarms = 0;
  mock.timers.reset();
  mock.method(console, "error", () => {});
});

test("requests that arrive together share one start", async () => {
  const app = create();
  const responses = await Promise.all([get(app, "/a"), get(app, "/b")]);
  assert.deepEqual(responses.map((response) => response.status), [200, 200]);
  assert.deepEqual(container.events, ["start image@new", "/a", "/b"]);
  assert.equal(container.env?.MYDRAWERS_CLIENT_IP_HEADER, "CF-Connecting-IP");
  assert.equal(container.env?.LITESTREAM_BUCKET, "notes");
  assert.equal(container.env?.MYDRAWERS_MODULES, "notes");
  assert.ok(!("GOOGLE_CLIENT_ID" in container.env));
});

test("the storage for files is passed on only if it is set", async () => {
  await get(create(), "/a");
  assert.ok(!Object.keys(container.env ?? {}).some((name) => /^MYDRAWERS_(S3|FILES)_/.test(name)));

  const s3 = ["ENDPOINT", "BUCKET", "REGION", "ACCESS_KEY_ID", "SECRET_ACCESS_KEY"];
  const names = [...s3.map((name) => `MYDRAWERS_S3_${name}`), "MYDRAWERS_FILES_QUOTA_GB"];
  const files = Object.fromEntries(names.map((name) => [name, `value of ${name}`]));
  container = new FakeContainer();
  await get(create({ ...ENV, ...files }), "/a");
  assert.deepEqual({ ...container.env, ...files }, container.env);
});

test("a request during the stop waits for the exit, then starts again", async () => {
  const app = create();
  await (await get(app, "/a")).text();
  await settle();
  const stop = app.alarm();
  await get(app, "/b");
  await stop;
  assert.deepEqual(container.events, [
    "start image@new", "/a", "signal 15", "exit", "start image@new", "/b",
  ]);
});

test("an open stream postpones the stop, but not forever", async () => {
  mock.timers.enable({ apis: ["Date"] });
  const app = create();
  await get(app, "/stream");
  await app.alarm();
  assert.ok(container.running);
  assert.equal(alarms, 2);
  mock.timers.tick(MAX_REQUEST_MS);
  await app.alarm();
  assert.ok(!container.running);
});

test("a stream that the client closed no longer counts", async () => {
  const app = create();
  await (await get(app, "/stream")).body?.cancel();
  await settle();
  await app.alarm();
  assert.ok(!container.running);
});

test("the image of the previous version ends before the new one starts", async () => {
  container.start({ image: "image@old", env: {} });
  await get(create(), "/a");
  assert.deepEqual(container.events, [
    "start image@old", "signal 15", "exit", "start image@new", "/a",
  ]);
});

test("without a bucket, or if the container exits, the answer is 503", async () => {
  assert.equal((await get(create({ ...ENV, LITESTREAM_BUCKET: "" }), "/a")).status, 503);
  assert.deepEqual(container.events, []);
  container.crashes = true;
  assert.equal((await get(create(), "/a")).status, 503);
  assert.deepEqual(container.events, ["start image@new"]);
});

test("any other address redirects to the public one", async () => {
  const fetch = (url: string) => worker.fetch(new Request(url) as never, ENV as never, {} as never);
  for (const other of ["http://notes.example.com", "https://mydrawers.someone.workers.dev"]) {
    const response = await fetch(`${other}//evil.example/login?next=/a`);
    assert.equal(response.status, 308);
    const location = response.headers.get("location");
    assert.equal(location, "https://notes.example.com//evil.example/login?next=/a");
  }
});
