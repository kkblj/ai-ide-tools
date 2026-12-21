import assert from 'node:assert/strict';
import test from 'node:test';
import {
  DOUBAO_CHAT_URL,
  extractDoubaoCookieEntriesFromInput,
  getDoubaoAccountDisplayName,
  getDoubaoAccountSubtitle,
  getDoubaoStatusTone,
  isDoubaoAccountLoggedIn,
  maskDoubaoCredential,
  type DoubaoAccount,
} from './doubao.ts';

function sampleAccount(overrides: Partial<DoubaoAccount> = {}): DoubaoAccount {
  return {
    id: 'doubao_1',
    label: '豆包主号',
    login_status: 'pending',
    created_at: 1700000000,
    last_used: 1700000000,
    ...overrides,
  };
}

test('DOUBAO_CHAT_URL points to requested Doubao chat channel URL', () => {
  assert.equal(
    DOUBAO_CHAT_URL,
    'https://www.doubao.com/chat/?channel=pc_lx_db_03&source=pc_lx_db_03',
  );
});

test('extractDoubaoCookieEntriesFromInput parses cookie headers, raw sessionid, multi-line batch, and cookie JSON arrays', () => {
  assert.deepEqual(
    extractDoubaoCookieEntriesFromInput(
      'Cookie: passport_csrf_token=abc; sessionid=deadbeef1234567890; uid_tt=u_1',
    ),
    ['passport_csrf_token=abc; sessionid=deadbeef1234567890; uid_tt=u_1'],
  );

  assert.deepEqual(
    extractDoubaoCookieEntriesFromInput(
      'cafebabe112233445566\nsessionid=feedface99887766; uid_tt=u_2\ncafebabe112233445566',
    ),
    ['cafebabe112233445566', 'sessionid=feedface99887766; uid_tt=u_2'],
  );

  const cookieArray = JSON.stringify([
    { name: 'ttwid', value: 'x' },
    { name: 'sessionid_ss', value: 'ss_token_99887766' },
  ]);
  assert.deepEqual(extractDoubaoCookieEntriesFromInput(cookieArray), [cookieArray]);

  const invalidCookieArray = JSON.stringify([{ name: 'ttwid', value: 'only_anon' }]);
  assert.deepEqual(extractDoubaoCookieEntriesFromInput(invalidCookieArray), []);

  assert.deepEqual(extractDoubaoCookieEntriesFromInput('foo=bar; hello=world'), []);
});

test('account display helpers and login status tones reflect session state accurately', () => {
  const pending = sampleAccount();
  assert.equal(isDoubaoAccountLoggedIn(pending), false);
  assert.equal(getDoubaoStatusTone(pending), 'pending');
  assert.equal(getDoubaoAccountDisplayName(pending), '豆包主号');
  assert.equal(getDoubaoAccountSubtitle(pending), null);

  const loggedIn = sampleAccount({
    login_status: 'logged_in',
    nickname: '小豆包',
    uid: 'uid_987654',
    session_id: 'sid_1234567890abcdef',
  });
  assert.equal(isDoubaoAccountLoggedIn(loggedIn), true);
  assert.equal(getDoubaoStatusTone(loggedIn), 'normal');
  assert.equal(getDoubaoAccountSubtitle(loggedIn), '小豆包 · UID: uid_987654');
  assert.equal(maskDoubaoCredential(loggedIn.session_id), 'sid_***cdef');
  assert.equal(maskDoubaoCredential('short'), '****');

  const expired = sampleAccount({ login_status: 'expired' });
  assert.equal(getDoubaoStatusTone(expired), 'expired');
});
