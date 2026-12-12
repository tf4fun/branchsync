import { type Change, type Check, type Query } from "#client/wire";
export declare function request<T>(url: string, body?: unknown): Promise<T>;
export declare function urlPath(path: string): string;
export declare function read(base: string, q: Query): Promise<{
    instance: string;
    rev: number;
    results: (Change | (Check & {
        unchanged: true;
    }))[];
}>;
export declare function segment(base: string, path: string, index: number, instance: string, at: number): Promise<{
    before: string;
    segment: string;
}>;
