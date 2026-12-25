import type { QueryClient } from '@tanstack/react-query';
import { commands } from '../api/tauri/bindings';
import type { GameConfig, GameSchema } from '../api/tauri/bindings.gen';

export function resolveGameSchemaFromGames(
  queryClient: QueryClient,
  gameId: string,
  games: readonly Pick<GameConfig, 'id' | 'game_type'>[],
): Promise<GameSchema | null> {
  const game = games.find((candidate) => candidate.id === gameId);
  if (!game) return Promise.resolve(null);
  return queryClient.fetchQuery({
    queryKey: ['gameSchema', game.game_type],
    queryFn: () => commands.getGameSchema(game.game_type),
    staleTime: 5 * 60 * 1000,
  });
}
