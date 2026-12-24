SELECT product_id, category FROM (VALUES
    (1, 'BOOKS'),
    (2, 'GAMES'),
    (3, 'BOOKS')
) AS products(product_id, category)
