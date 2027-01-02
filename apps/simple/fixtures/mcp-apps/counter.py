"""A stdio MCP Apps server. Run with Python 3, optionally with --embedded."""

import json
import sys

URI = "ui://counter/main.html"
MIME = "text/html;profile=mcp-app"
HTML = """<!doctype html><meta charset=utf-8>
<style>
:root { color-scheme: light dark; font: 16px system-ui }
body { display: grid; justify-items: center; gap: 14px; margin: 28px }
output { font-size: 52px; font-variant-numeric: tabular-nums }
button { padding: 8px 20px; border-radius: 18px; cursor: pointer }
</style>
<strong>Local counter</strong><output>…</output>
<div><button disabled>−</button> <button disabled>+</button></div>
<script>
const send = message => parent.postMessage({jsonrpc:"2.0", ...message}, "*");
const display = document.querySelector("output");
window.addEventListener("message", ({source, data}) => {
  if (source !== parent) return;
  if (data.id === 1 && data.result) send({method:"ui/notifications/initialized"});
  if (data.method !== "ui/notifications/tool-result") return;
  display.value = data.params.structuredContent.count;
  document.querySelectorAll("button").forEach((button, index) => {
    button.disabled = false;
    button.onclick = () => display.value = Number(display.value) + (index ? 1 : -1);
  });
});
send({id:1, method:"ui/initialize", params:{protocolVersion:"2026-01-26",
  appCapabilities:{}, appInfo:{name:"counter", version:"1"}}});
</script>"""
RESOURCE = {"uri": URI, "mimeType": MIME, "text": HTML}
TOOL = {
    "name": "show_counter",
    "description": "Display an interactive counter with the given starting value.",
    "inputSchema": {"type": "object", "properties": {"start": {"type": "integer"}}},
    "_meta": {"ui": {"resourceUri": URI}},
}


def result(method, params):
    if method == "initialize":
        if "--app-only" in sys.argv:
            extensions = params["capabilities"]["extensions"]
            assert MIME in extensions["io.modelcontextprotocol/ui"]["mimeTypes"]
        return {
            "protocolVersion": params["protocolVersion"],
            "serverInfo": {"name": "counter", "version": "1"},
            "capabilities": {"tools": {}, "resources": {}},
        }
    if method == "tools/list":
        tools = [TOOL]
        if "--app-only" in sys.argv:
            tools.append({
                "name": "private_button",
                "inputSchema": {"type": "object"},
                "_meta": {"ui": {"visibility": ["app"]}},
            })
        return {"tools": tools}
    if method == "resources/read" and params.get("uri") == URI:
        return {"contents": [RESOURCE]}
    if method == "tools/call" and params.get("name") == TOOL["name"]:
        count = params.get("arguments", {}).get("start", 0)
        content = [{"type": "text", "text": f"The counter starts at {count}."}]
        if "--embedded" in sys.argv:
            content.append({"type": "resource", "resource": RESOURCE})
        return {"content": content, "structuredContent": {"count": count}}
    if method == "ping":
        return {}
    return None


if __name__ == "__main__":
    for line in sys.stdin:
        request = json.loads(line)
        if "id" not in request:
            continue
        response = {"jsonrpc": "2.0", "id": request["id"]}
        value = result(request["method"], request.get("params", {}))
        if value is None:
            response["error"] = {"code": -32601, "message": "Unknown method"}
        else:
            response["result"] = value
        print(json.dumps(response), flush=True)
