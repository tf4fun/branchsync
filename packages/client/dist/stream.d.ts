import { type Event, type Query } from "#client/wire";
export declare class Overflow extends Error {
    event: Event;
    constructor(event: Event);
}
export declare function sse(body: ReadableStream<Uint8Array>, maxEvent?: number): AsyncGenerator<Event, void, unknown>;
export declare function stream(base: string, q: Query, signal?: AbortSignal): AsyncGenerator<Event, void, unknown>;
