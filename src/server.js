const { createApp } = require('./app');

const PORT = process.env.PORT || 3000;
const AUTH_USER = process.env.AUTH_USER;
const AUTH_PASS = process.env.AUTH_PASS;

const app = createApp({ authUser: AUTH_USER, authPass: AUTH_PASS });

const server = app.listen(PORT, (error) => {
  if (error) {
    console.error(`Failed to start on port ${PORT}: ${error.message}`);
    process.exit(1);
  }
  console.log(`Gigaset Phonebook Server running on port ${PORT}`);
  console.log(`Web UI: http://localhost:${PORT}`);
  console.log(`Phonebook XML: http://localhost:${PORT}/phonebook.xml`);
  if (AUTH_USER && AUTH_PASS) {
    console.log('Basic authentication enabled');
  } else {
    console.log('Warning: No authentication configured');
  }
});

// As the first process in a container Node ignores SIGTERM by default, and
// Docker would wait 10 seconds and then kill it
for (const signal of ['SIGTERM', 'SIGINT']) {
  process.on(signal, () => {
    server.close(() => process.exit(0));
    setTimeout(() => process.exit(0), 3000).unref();
  });
}
