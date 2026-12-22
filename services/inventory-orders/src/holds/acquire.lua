-- Coordinate competing baskets before taking PostgreSQL locks (L29).
-- Provisional keys live for at most two seconds if validation or commit fails.
-- The committed lease replaces the provisional marker with its durable fence.
for _,key in ipairs(KEYS) do
    if redis.call('EXISTS',key) == 1 then return 0 end
end
for _,key in ipairs(KEYS) do
    redis.call('SET',key,ARGV[1],'NX','EX',2)
end
return 1
