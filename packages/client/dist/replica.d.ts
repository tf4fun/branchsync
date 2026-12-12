import { type Json, type Event, type Profile, type Query } from "#client/wire";
import { type Shape } from "#client/shape";
export interface Held {
    doc: Json;
    appliedVersion: number;
    verifiedVersion: number;
    hash: string;
}
export declare class Replica {
    shape: Shape;
    profile: Profile;
    instance?: string;
    private generation;
    private windows;
    private refresh;
    paths: Map<string, Held>;
    constructor(shape: Shape, profile?: Profile);
    recovery(): Pick<Query, "instance" | "have">;
    apply(e: Event, generation?: number): Promise<void>;
    follow(base: string, q: Query, signal?: AbortSignal): AsyncGenerator<Event, void, unknown>;
}
export declare class Gap extends Error {
}
