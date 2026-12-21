/**
 * An error whose message is meant for the user, with the HTTP status to send.
 */
class AppError extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

/**
 * Send an error as JSON. Unexpected errors are logged and only the fallback
 * message reaches the client.
 */
function sendError(res, error, fallback) {
  if (error instanceof AppError) {
    return res.status(error.status).json({ error: error.message });
  }
  console.error(`${fallback}:`, error);
  return res.status(500).json({ error: fallback });
}

module.exports = { AppError, sendError };
