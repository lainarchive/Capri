export function transparentPanelSrcdoc(html: string): string {
  const style =
    "<style>html{color-scheme:dark}html,body{background-color:transparent!important;background:transparent!important}</style>";
  const head = /<head\b[^>]*>/i;
  if (head.test(html)) return html.replace(head, (opening) => `${opening}${style}`);
  const root = /<html\b[^>]*>/i;
  if (root.test(html)) return html.replace(root, (opening) => `${opening}<head>${style}</head>`);
  return `<head>${style}</head>${html}`;
}
