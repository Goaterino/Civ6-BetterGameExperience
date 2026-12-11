-- Out-of-game test of the absent-player block of src/partie.lua: once every connected human has
-- ended its turn, the host ends the turn of each player who is not connected.
--   lua startup_proxy/tests/test_partie.lua
local function ReadFile(path)
	local f = assert(io.open(path, "rb"));
	local s = f:read("a");
	f:close();
	return s;
end

local dir = (arg and arg[0] or ""):match("^(.*)[/\\]") or ".";
local SOURCE = ReadFile(dir .. "/../src/partie.lua");

local failures = 0;
local function Expect(name, ok)
	print((ok and "ok      " or "FAIL    ") .. name);
	if not ok then failures = failures + 1; end
end

-- A network game hosted by `host`; `players`: id -> { connected, active }, changed by the test.
-- Only the native function of the absent-player block exists, so the other blocks stay off.
local function NewGame(host, players)
	local game = { turn = 1, sent = {}, handlers = {} };
	local Events = setmetatable({}, { __index = function(t, name)
		local event = { Add = function(f)
			game.handlers[name] = game.handlers[name] or {};
			table.insert(game.handlers[name], f);
		end };
		rawset(t, name, event);
		return event;
	end });
	local ids = {};
	for id in pairs(players) do table.insert(ids, id); end
	table.sort(ids);
	local env = {
		pcall = pcall, tostring = tostring, tonumber = tonumber, type = type, ipairs = ipairs, pairs = pairs,
		string = string, table = table, os = os,
		Events = Events,
		SlotStatus = { SS_TAKEN = 1 },
		GameConfiguration = {
			IsNetworkMultiplayer = function() return true; end,
			IsPlayByCloud = function() return false; end,
			IsPaused = function() return false; end,
		},
		Network = {
			GetLocalPlayerID = function() return host; end,
			GetGameHostPlayerID = function() return host; end,
			IsGameHost = function() return true; end,
			IsPlayerConnected = function(id) return players[id].connected; end,
		},
		Game = { GetCurrentGameTurn = function() return game.turn; end },
		PlayerManager = { GetAliveMajorIDs = function() return ids; end },
		PlayerConfigurations = {},
		Players = {},
		Civ6Proxy_Journal = function() end,
		-- Records the end; the game applies it later (the test sets `active`).
		Civ6Proxy_EndTurnFor = function(id)
			table.insert(game.sent, id);
			return players[id].active and 1 or 0;
		end,
	};
	for id, p in pairs(players) do
		env.PlayerConfigurations[id] = { GetSlotStatus = function() return 1; end };
		env.Players[id] = { IsTurnActive = function() return p.active; end, IsAlive = function() return p.dead ~= true; end };
	end
	assert(load(SOURCE, "@partie.lua", "t", env))();
	function game.Fire(name, ...)
		for _, f in ipairs(game.handlers[name] or {}) do f(...); end
	end
	return game;
end

-- Host 0, player 1 not connected, two game turns.
do
	local players = { [0] = { connected = true, active = true }, [1] = { connected = false, active = true } };
	local game = NewGame(0, players);
	game.turn = 100;
	players[0].active = false;
	game.Fire("PlayerTurnDeactivated", 0);
	Expect("the host ends the absent player's turn", #game.sent == 1 and game.sent[1] == 1);
	game.Fire("GameCoreEventPublishComplete");
	game.Fire("GameCoreEventPublishComplete");
	Expect("its end is sent once while the game applies it", #game.sent == 1);
	players[1].active = false;
	game.Fire("PlayerTurnDeactivated", 1);
	game.turn = 101;
	players[0].active, players[1].active = true, true;
	game.Fire("PlayerTurnActivated", 0);
	game.Fire("PlayerTurnActivated", 1);
	game.Fire("GameCoreEventPublishComplete");
	Expect("nothing while the host plays", #game.sent == 1);
	players[0].active = false;
	game.Fire("PlayerTurnDeactivated", 0);
	Expect("the next turn's is ended too", #game.sent == 2 and game.sent[2] == 1);
end

-- BGE-56BC04, host 0, player 1 not connected: at turn 101 the host ended player 1's turn, then the
-- World Congress segment of the same game turn made both players' turns active again. Once the host
-- had voted, the game waited for player 1. Both changes came in the same second; here the events
-- come after both, the order that leaves Lua the least to see.
do
	local players = { [0] = { connected = true, active = true }, [1] = { connected = false, active = true } };
	local game = NewGame(0, players);
	game.turn = 101;
	players[0].active = false;
	game.Fire("PlayerTurnDeactivated", 0);
	Expect("turn 101: the absent player's turn is ended", #game.sent == 1 and game.sent[1] == 1);
	players[1].active = false;
	players[0].active, players[1].active = true, true;
	game.Fire("PlayerTurnDeactivated", 1);
	game.Fire("PlayerTurnActivated", 0);
	game.Fire("PlayerTurnActivated", 1);
	game.Fire("GameCoreEventPublishComplete");
	Expect("World Congress: nothing while the host votes", #game.sent == 1);
	players[0].active = false;
	game.Fire("PlayerTurnDeactivated", 0);
	Expect("World Congress: the absent player's turn is ended too", #game.sent == 2 and game.sent[2] == 1);
	game.Fire("GameCoreEventPublishComplete");
	Expect("World Congress: and only once", #game.sent <= 2);
end

print(failures == 0 and "all passed" or (failures .. " failure(s)"));
os.exit(failures == 0 and 0 or 1);
