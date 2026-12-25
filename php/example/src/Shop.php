<?php

// The shop's database. A real shop has this in its own.

declare(strict_types=1);

final class Shop
{
    private readonly PDO $db;

    public function __construct(string $file)
    {
        // The timeout is how long to wait for another request's write.
        $this->db = new PDO("sqlite:$file", options: [PDO::ATTR_TIMEOUT => 5]);
        $this->db->exec('CREATE TABLE IF NOT EXISTS orders
            (partner TEXT PRIMARY KEY, product TEXT, reference TEXT, amount TEXT)');
        // One row is one credit. The key is what makes it happen once.
        $this->db->exec('CREATE TABLE IF NOT EXISTS credits
            (provider TEXT, reference TEXT, PRIMARY KEY (provider, reference))');
        // Hashes of the access tokens given to the provider (HMAC only).
        $this->db->exec('CREATE TABLE IF NOT EXISTS tokens (hash TEXT PRIMARY KEY, ends INTEGER)');
    }

    public function add(string $partner, string $product, string $reference, string $amount): void
    {
        $this->run('INSERT INTO orders VALUES (?, ?, ?, ?)', [$partner, $product, $reference, $amount]);
    }

    /** @return ?array{partner: string, product: string, reference: string, amount: string} */
    public function order(string $partner): ?array
    {
        return $this->run('SELECT * FROM orders WHERE partner = ?', [$partner])->fetch(PDO::FETCH_ASSOC) ?: null;
    }

    /** Credits an order; a second time changes nothing. */
    public function creditOnce(string $reference): void
    {
        // A real shop writes this row and delivers the goods in one transaction.
        $this->run("INSERT OR IGNORE INTO credits VALUES ('latih', ?)", [$reference]);
    }

    public function credits(string $reference): int
    {
        return (int) $this->run('SELECT COUNT(*) FROM credits WHERE reference = ?', [$reference])->fetchColumn();
    }

    public function keepToken(#[\SensitiveParameter] string $token, int $ends): void
    {
        $this->run('INSERT INTO tokens VALUES (?, ?)', [hash('sha256', $token), $ends]);
    }

    public function knowsToken(#[\SensitiveParameter] string $token): bool
    {
        return $this->run('SELECT 1 FROM tokens WHERE hash = ? AND ends > ?', [hash('sha256', $token), time()])
            ->fetchColumn() !== false;
    }

    /** @param list<string|int> $values */
    private function run(string $sql, array $values): PDOStatement
    {
        $statement = $this->db->prepare($sql);
        $statement->execute($values);

        return $statement;
    }
}
