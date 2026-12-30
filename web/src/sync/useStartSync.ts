import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';

import { createSync } from '../api';

export function useStartSync() {
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  return useMutation({
    mutationFn: (hosts: string[]) => createSync(hosts),
    onSuccess: async (sync) => {
      queryClient.setQueryData(['syncs', sync.id], sync);
      await queryClient.invalidateQueries({ queryKey: ['syncs'] });
      await navigate({ to: '/sync/$syncId', params: { syncId: sync.id } });
    },
  });
}
