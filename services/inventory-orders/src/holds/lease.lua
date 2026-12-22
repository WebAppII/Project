-- First half of KEYS holds leases, second half holds version markers (L29).
-- Compare fixed-width decimal tokens as strings to preserve all bigint bits.
local n = #KEYS / 2
local token, deadline, active = ARGV[1], ARGV[2], ARGV[3] == '1'
local stamp = token .. (active and '0' or '1')
local now = redis.call('TIME')
if tonumber(deadline) <= tonumber(now[1])*1000 + math.floor(tonumber(now[2])/1000) then
    return 0
end
-- Preflight the complete basket before mutating any seat.
if active then
    for i=1,n do
        local latest = redis.call('GET',KEYS[n+i])
        local owner = redis.call('GET',KEYS[i])
        if (latest and latest > stamp) or (owner and owner > token) then return 0 end
    end
end
for i=1,n do
    local latest = redis.call('GET',KEYS[n+i])
    if not latest or latest <= stamp then
        redis.call('SET',KEYS[n+i],stamp,'PXAT',deadline)
        if active then
            if not redis.call('SET',KEYS[i],token,'NX','PXAT',deadline) then
                redis.call('SET',KEYS[i],token,'XX','PXAT',deadline)
            end
        elseif redis.call('GET',KEYS[i]) == token then
            redis.call('DEL',KEYS[i])
        end
    end
end
return 1
