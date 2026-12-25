/* The failures of the host effects of a Haskell program (ADR 0196), the same on every system. */
enum {
    RC_NOT_FOUND = -1, RC_PERMISSION = -2, RC_UNSUPPORTED = -3, RC_EXISTS = -4, RC_BUSY = -5,
    RC_FULL = -6, RC_WRONG_TYPE = -7, RC_VANISHED = -8, RC_CLOSED = -9, RC_WRONG_WAY = -10,
    RC_EOF = -11, RC_NOT_EMPTY = -12, RC_INVALID = -13, RC_NOT_DIRECTORY = -14, RC_RUNNING = -15
};
