// A reverse-DNS name within DNS's own limits (RFC 1035: labels of 1 to 63 characters, 253 in
// all), lowercase so that one app has one spelling.
const APP_LABEL = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/;
const MAX_APP_ID_LENGTH = 253;

/** What an app id may be, for messages. */
export const APP_ID_RULE =
  'a reverse-DNS name such as "com.example.notes": two or more dot-separated labels of lowercase ASCII letters, digits and inner hyphens, each at most 63 characters, 253 in all';

/** Whether `id` can name an app in an update manifest. */
export function isAppId(id: string): boolean {
  const labels = id.split(".");
  return (
    id.length <= MAX_APP_ID_LENGTH &&
    labels.length >= 2 &&
    labels.every((label) => APP_LABEL.test(label))
  );
}
