import { useQuery } from '@tanstack/react-query';

import { instanceQuery, passkeysQuery } from '../api';

export function useMyPasskeys() {
  const instance = useQuery(instanceQuery);
  const passkeys = useQuery({ ...passkeysQuery, throwOnError: false });
  const login = instance.data?.login;
  const all = passkeys.data ?? [];
  return {
    login,
    ready: login !== undefined && passkeys.isSuccess,
    mine: all.filter((passkey) => passkey.login === login),
    all,
  };
}
