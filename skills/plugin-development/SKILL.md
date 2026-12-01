---
name: plugin-development
description: How to build, install and check a Capri plugin. Load this before writing any plugin.
---

# Building a Capri plugin

A plugin is a folder with a `capri-plugin.json` manifest. Write it under `.capri/plugins/<id>/` in the project, install it with `plugin_manager`, then call its tools to prove they work.

## Manifest

```json
{
  "id": "hex-color",
  "name": "Hex Color",
  "version": "1.0.0",
  "description": "Convert hex colors to RGB and HSL.",
  "tools": [
    {
      "name": "convert",
      "description": "Convert a hex color such as #ff8800 to RGB and HSL.",
      "command": ["node", "${PLUGIN_DIR}/convert.mjs"],
      "input_schema": {
        "type": "object",
        "properties": { "hex": { "type": "string" } },
        "required": ["hex"]
      }
    }
  ],
  "skills": [{ "name": "hex-color", "description": "When to use the converter.", "path": "SKILL.md" }],
  "mcp": [],
  "panels": [{ "id": "swatch", "title": "Swatch", "path": "panel.html" }]
}
```

Rules Capri checks on install:
- `id`: lowercase letters, digits and dashes, starting with a letter or digit, at most 64 characters.
- Tool names: lowercase letters, digits and underscores, at most 48 characters, unique in the plugin.
- Every `path` is relative to the plugin folder, with no `..`, and must exist.
- Manifest under 256 KB. Leave out sections you don't need or use `[]`.

## Tools

- `command` is an argv list, not a shell string. `${PLUGIN_DIR}` expands to the installed plugin folder. The process runs in the project folder.
- The tool's arguments arrive as one JSON object on stdin. Write the result to stdout, as JSON when you can.
- Exit non-zero on failure and write the reason to stderr.
- It must finish within 60 seconds and print less than 1 MB.
- Use what is already on the machine: `node` scripts (.mjs, no npm installs) work everywhere Capri runs. Don't assume Python or bash exist; Windows users are common.
- Stay inside the project folder for any file the tool reads or writes.

## Skills

A skill is a markdown file. Only its name and description are shown to the model until it is loaded with `load_skill`, so make the description say when to use it.

## Panels

A panel is one self-contained HTML file shown in the sidebar, in a sandboxed iframe with scripts allowed and no network, storage or parent access. Inline all CSS and JS. Match Capri's dark glass look: background `transparent`, text `#e8e8ee`, accent `#0a84ff`, system font, 13px.

## MCP servers

Use the same shape as Capri's MCP settings. Only add one when the plugin really wraps an MCP server.

## Workflow

1. Ask one short question only if the request is truly unclear; otherwise pick sensible defaults.
2. Write the manifest and files with the file tools.
3. Call `plugin_manager` with `{"action":"install","path":".capri/plugins/<id>"}` (add `"replace":true` when updating). The user approves it.
4. If install fails, read the error, fix the files and install again.
5. Call each new tool once with a realistic input and check the output.
6. Tell the user what the plugin does, which tools and panels it added, and how to use it. Keep it short.
