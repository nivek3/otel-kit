import { check, fail } from 'k6';
import { scenario } from 'k6/execution';
import http from 'k6/http';

const host = __ENV.TARGET_HOST || '127.0.0.1';
const users = `http://${host}:8081/users`;
const articles = `http://${host}:8082/articles`;
const ok = http.expectedStatuses(200);
const notFound = http.expectedStatuses(404);

export const options = {
  scenarios: {
    authorLookup: {
      executor: 'constant-arrival-rate',
      rate: 50,
      timeUnit: '1s',
      duration: '2m',
      // Keep the arrival rate steady during local latency spikes of up to 4s.
      preAllocatedVUs: 200,
    },
  },
  thresholds: {
    http_req_failed: ['rate==0'],
    checks: ['rate==1'],
    dropped_iterations: ['count==0'],
  },
};

function create(url, data) {
  const response = http.post(url, JSON.stringify(data), {
    headers: { 'Content-Type': 'application/json' },
    responseCallback: ok,
  });
  if (response.status !== 200) {
    fail(`POST ${url} failed: ${response.status} ${response.body}`);
  }
  return response.json('id');
}

export function setup() {
  const authorId = create(users, { name: 'John Doe', email: 'john@example.com' });
  const articleId = create(articles, {
    title: 'First article',
    content: 'Hello',
    author_id: authorId,
  });
  return { authorId, articleId, missingId: Math.max(999, authorId + 1) };
}

export default function ({ authorId, articleId, missingId }) {
  const missing = scenario.iterationInTest % 10 === 9;
  const id = missing ? missingId : authorId;
  const response = http.get(`${articles}/author/${id}`, {
    responseCallback: missing ? notFound : ok,
  });

  if (missing) {
    check(response, { 'missing author returns 404': (r) => r.status === 404 });
  } else {
    check(response, {
      'author lookup returns the created article': (r) =>
        r.status === 200 && r.json().some((article) => article.id === articleId),
    });
  }
}
