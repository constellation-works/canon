"""One error type for every refusal; the envelope carries its fields."""


class ToolError(Exception):
    """A refusal with a stable `code`, a message a person can act on and a bounded `detail`."""

    def __init__(self, code, message, retryable=False, detail=None):
        super().__init__(message)
        self.code = code
        self.message = message
        self.retryable = retryable
        self.detail = detail

    def envelope(self):
        """The exec protocol's failure envelope."""
        error = {"code": self.code, "message": self.message, "retryable": self.retryable}
        if self.detail is not None:
            error["detail"] = self.detail
        return {"ok": False, "error": error}
