export function isWellFormed(s) {
    // In Unicode mode a valid surrogate pair matches as one non-BMP code point.
    return !/[\uD800-\uDFFF]/u.test(s);
}
