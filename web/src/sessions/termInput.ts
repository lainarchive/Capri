export function passiveReport(d: string): boolean {
  if (d === "\x1b[I" || d === "\x1b[O") return true;
  const wheelOrHover = (b: number) => (b & 64) !== 0 || ((b & 32) !== 0 && (b & 3) === 3);
  const mouse = /^\x1b\[<(\d+);\d+;\d+[Mm]$/.exec(d);
  if (mouse) return wheelOrHover(Number(mouse[1]));
  if (d.length === 6 && d.startsWith("\x1b[M")) return wheelOrHover(d.charCodeAt(3) - 32);
  return /^\x1b\[\d+;\d+R$|^\x1b\[[?>][\d;]*c$|^\x1b\[\?[\d;]*\$y$|^\x1b\[\?\d*u$|^\x1b\[\d+(;\d+)*t$|^\x1b\][^\x07\x1b]*(\x07|\x1b\\)$|^\x1bP[^\x1b]*\x1b\\$/.test(d);
}

export const leavesDraft = (d: string): boolean => !(d === "\r" || d === "\x03" || d === "\x15" || (d.endsWith("\r") && !d.includes("\x1b")));
