SELECT store_id, city, SUM(visits) AS visits FROM (VALUES
    (1, 'LIMA', 9223372036854775807),
    (1, 'LIMA', 2),
    (2, 'QUITO', 9007199254740992),
    (2, 'QUITO', 1)
) AS counted(store_id, city, visits)
GROUP BY store_id, city
