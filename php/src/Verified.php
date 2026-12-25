<?php

declare(strict_types=1);

namespace Straventa\LatihSnap;

/** A callback whose signature is right. */
final class Verified
{
    public function __construct(
        /** The exact bytes the signature covers. Parse these, not the received ones. */
        public readonly string $body,
        public readonly KeySlot $key,
    ) {
    }
}
