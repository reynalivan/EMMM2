import { MutationCache, QueryCache, QueryClient } from '@tanstack/react-query';

/**
 * Global failure log. It never toasts: many mutations are awaited with `mutateAsync` inside a
 * `try/catch` that already reports to the user, so a global toast would double up. It exists so
 * a query or mutation without its own `onError` leaves a trace instead of failing silently.
 */
const queryCache = new QueryCache({
  onError: (error, query) => {
    if (query.meta?.silent === true) return;
    console.error('Query failed', query.queryKey, error);
  },
});

const mutationCache = new MutationCache({
  onError: (error, _variables, _onMutateResult, mutation) => {
    if (mutation.options.onError || mutation.meta?.silent === true) return;
    console.error(
      'Mutation failed without an onError handler',
      mutation.options.mutationKey,
      error,
    );
  },
});

export const queryClient = new QueryClient({
  queryCache,
  mutationCache,
  defaultOptions: {
    queries: {
      staleTime: 1000 * 60 * 5,
      retry: 1,
      refetchOnWindowFocus: false,
    },
  },
});
