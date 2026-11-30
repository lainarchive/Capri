import json
import sys


for line in sys.stdin:
    request = json.loads(line)
    method = request.get("method")
    request_id = request.get("id")
    if method == "initialize":
        response = {
            "jsonrpc": "2.0",
            "id": request_id,
            "result": {
                "protocolVersion": request["params"]["protocolVersion"],
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "fixture", "version": "1"},
            },
        }
    elif method == "notifications/initialized":
        continue
    elif method == "tools/list":
        tools = [
            {
                "name": "echo",
                "description": "Echo text",
                "inputSchema": {
                    "type": "object",
                    "properties": {"text": {"type": "string"}},
                },
            }
        ]
        result = {"tools": tools}
        if (request.get("params") or {}).get("cursor") == "page-2":
            result = {"tools": [{"name": "echo_again", "inputSchema": {"type": "object"}}]}
        else:
            result["nextCursor"] = "page-2"
        response = {
            "jsonrpc": "2.0",
            "id": request_id,
            "result": result,
        }
    elif method == "tools/call":
        response = {
            "jsonrpc": "2.0",
            "id": request_id,
            "result": {
                "content": [
                    {"type": "text", "text": request["params"]["arguments"]["text"]}
                ],
                "isError": False,
            },
        }
    else:
        continue
    sys.stdout.write(json.dumps(response) + "\n")
    sys.stdout.flush()
