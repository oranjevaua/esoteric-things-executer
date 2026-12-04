-- the client has no working loadstring: it refuses the call because the
-- thread has no context of a script.  This one hands the source to the
-- host, which compiles it, and the agent loads the result.
--
-- The local shadows the global one, so the scripts of the game keep
-- seeing the stub of the client and are not touched.
--
-- A yield is refused inside a pcall in the thread of the game, and a
-- script that loads its code there must not go on with a wrong answer:
-- the flag tells the agent to run the whole chunk where a yield is
-- allowed.
local loadstring = function(src)
    if not coroutine.isyieldable() then __wieen_ny = true; error("wieen-needs-yield") end
    return coroutine.yield(src)
end
