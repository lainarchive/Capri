export { LocalPluginsPage as PluginsPage } from "./LocalPluginsPage";

export function addsOf(plugin: { tools: number; hooks: number; category: string }): string[] {
  const details: string[] = [];
  if (plugin.tools) details.push(`${plugin.tools} tools`);
  if (plugin.hooks) details.push(`${plugin.hooks} hooks`);
  if (plugin.category) details.push(plugin.category);
  return details;
}
