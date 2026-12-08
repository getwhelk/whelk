import { createServer } from "node:http";

const TURN = [
  { type: "message_start", message_id: "a1", role: "assistant" },
  { type: "message_delta", message_id: "a1", channel: "text", text: "Two files." },
  { type: "message_end", message_id: "a1", stop_reason: "natural" },
  { type: "done" },
];

function json(response, status, body) {
  response.writeHead(status, { "Content-Type": "application/json" });
  response.end(JSON.stringify(body));
}

function stream(response, frames) {
  response.writeHead(200, { "Content-Type": "text/event-stream" });
  response.end(frames.join(""));
}

const server = createServer((request, response) => {
  const url = new URL(request.url, "http://localhost");
  request.resume();
  request.on("end", () => {
    if (request.method === "GET" && url.pathname === "/app") return json(response, 200, { protocol: 1 });
    if (request.method === "GET" && url.pathname === "/v1/models") {
      return json(response, 200, { data: [{ id: "whelk/code", whelk_exposure: "local" }] });
    }
    if (request.method === "GET" && url.pathname === "/events" && url.searchParams.get("since") === "-1") {
      return stream(response, TURN.map((event, n) => `id: ${n + 1}\ndata: ${JSON.stringify(event)}\n\n`));
    }
    if (request.method === "POST" && url.pathname === "/session") return json(response, 200, { session_id: "ses_1" });
    if (request.method === "POST" && url.pathname === "/v1/chat/completions") {
      return stream(response, [
        'data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"Hi."},"finish_reason":"stop"}]}\n\n',
        "data: [DONE]\n\n",
      ]);
    }
    if (request.method === "DELETE") return json(response, 200, { torn_down: true });
    if (request.method === "POST") return json(response, 200, {});
    return json(response, 404, { error: "no route" });
  });
});

server.listen(0, "127.0.0.1", () => {
  process.stdout.write(`${server.address().port}\n`);
});
