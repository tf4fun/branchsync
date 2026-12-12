export type Evidence = {
    id: string;
    expect: string;
    instance: string;
    at: number;
};
export type Outcome<T = string> = {
    outcome: "open" | "superseded";
} | {
    outcome: "admitted";
    record: T;
} | {
    outcome: "unknown";
    reason: "released" | "restarted" | "expired";
};
export declare function outcome(t: {
    instance: string;
    op: string;
    heldSince: number | null;
    ops: {
        id: string;
        after: string | null;
    }[];
}, q: Evidence): Outcome;
