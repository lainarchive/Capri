export interface DiffComment {
  id: string;
  path: string;
  side: "old" | "new";
  line: number;
  lineText: string;
  comment: string;
}

export function composeDiffComments(comments: DiffComment[]): string {
  return `Review comments:\n${comments.map((item) => `- ${item.path}:${item.line} (${item.side}): ${item.comment}\n  > ${item.lineText}`).join("\n")}`;
}
