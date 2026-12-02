export type DetailsPosition = "beside" | "below";
export type CommitBoxPosition = "bottom" | "top";

export function readDetailsPosition(): DetailsPosition {
  return "beside";
}

export function writeDetailsPosition(_position: DetailsPosition): void {}

export function useDetailsPosition(): DetailsPosition {
  return "beside";
}

export function readCommitBoxPosition(): CommitBoxPosition {
  return "bottom";
}

export function writeCommitBoxPosition(_position: CommitBoxPosition): void {}

export function useCommitBoxPosition(): CommitBoxPosition {
  return "bottom";
}
