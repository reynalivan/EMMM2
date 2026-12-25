import { useQuery } from '@tanstack/react-query';
import { commands, type GameModDiagnosticsReport } from '@/shared/api/tauri/bindings';

export function useWorkspaceModDiagnosticsQuery(gameId: string | null) {
  return useQuery<GameModDiagnosticsReport>({
    queryKey: ['workspaceModDiagnostics', gameId],
    queryFn: () => commands.auditGameModDiagnostics(gameId!),
    enabled: false,
  });
}
