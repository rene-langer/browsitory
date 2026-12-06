export interface FindRange {
  start: number;
  end: number;
}

export interface FindStatus {
  query: string;
  count: number;
  current: number | null;
  capped: boolean;
  notLoadedLines: number;
  notLoadedFiles: number;
}

export function findInText(_text: string, _query: string, _matchCase: boolean): FindRange[] {
  return [];
}

export function findStatusText(_status: FindStatus): string {
  return "";
}
